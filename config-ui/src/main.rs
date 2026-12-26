#![windows_subsystem = "windows"]

mod text_input;
mod theme;
mod widgets;

use std::path::PathBuf;
use std::ptr::null_mut;

use config_ui_core::form::FormState;
use config_ui_core::keybinds::{self, Binding};
use config_ui_core::load::{LoadError, config_to_json, load_from_source};
use config_ui_core::scheme_prefs::{SchemePrefs, default_state_path};
use config_ui_core::schemes::{SchemeInfo, catalog_schemes, curated_schemes};
use config_ui_core::settings::{self, Kind, SettingValue, SETTINGS};
use config_ui_core::ssh::{self, SshConnection};
use config_ui_core::tab_commands::{self, TabButtonCommand};
use gpui::{
    actions, div, prelude::*, px, rgb, rgba, size, uniform_list, AnyElement, App, Bounds, Context, Entity,
    Focusable, KeyBinding, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Rgba, ScrollStrategy, UniformListScrollHandle, Window, WindowBounds, WindowOptions,
};
use notify::Watcher;
use text_input::{TextInput, bind_input_keys};
use widgets::{segment, toggle};

#[cfg(windows)]
use winapi::shared::minwindef::TRUE;
#[cfg(windows)]
use winapi::shared::windef::HICON;
#[cfg(windows)]
use winapi::um::wingdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
#[cfg(windows)]
use winapi::um::winuser::{
    CreateIconIndirect, GetDC, ICONINFO, ReleaseDC, SendMessageW, ICON_BIG, ICON_SMALL,
    WM_SETICON,
};

actions!(config_ui, [Quit, MoveFocusNext, MoveFocusPrev]);

const SLIDER_MIN: f32 = 8.0;
const SLIDER_MAX: f32 = 24.0;
const LINE_HEIGHT_MIN: f32 = 0.8;
const LINE_HEIGHT_MAX: f32 = 2.5;
const OPACITY_MIN: f32 = 0.1;
const OPACITY_MAX: f32 = 1.0;

/// 已由手写滑条行渲染的注册表 key：通用行渲染器跳过，避免同屏出现两份控件
const HAND_SLIDERS: &[&str] = &["font_size", "line_height", "window_background_opacity"];

/// 滑条行右侧数值：固定宽度 + 右对齐 + 等宽字体，避免 99%→100% 位数变化造成视觉跳动。
fn slider_value_box(text: String) -> gpui::Div {
    div()
        .w(px(64.))
        .flex_shrink_0()
        .text_right()
        .font_family("JetBrains Mono")
        .text_size(px(12.))
        .text_color(theme::fg_dim())
        .child(text)
}

/// 文本框行右侧占位：与滑条数值同宽，让文本框右沿与滑条轨道右沿对齐。
fn slider_spacer() -> gpui::Div {
    div().w(px(64.)).flex_shrink_0()
}

/// 侧栏底部的五色图例：每个色块是一个小胶囊，名称与 HEX 与参考色卡一致。
fn palette_legend() -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .children(theme::ORCA_PALETTE.iter().map(|swatch| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_full()
                .bg(theme::surface_on_dark())
                .child(
                    div()
                        .w(px(24.))
                        .h(px(12.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(swatch.color))
                        .border_1()
                        .border_color(theme::border_on_dark()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .text_color(theme::fg_on_dark())
                        .child(swatch.name),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family("JetBrains Mono")
                        .text_size(px(9.))
                        .text_color(theme::fg_on_dark_dim())
                        .child(swatch.hex),
                )
        }))
}

/// 「关于」页的五张完整色卡，直接复用参考图的名称、HEX 与前后景关系。
fn palette_cards() -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .gap_3()
        .children(theme::ORCA_PALETTE.iter().map(|swatch| {
            let fg = if swatch.dark_text {
                theme::velvet_ink()
            } else {
                theme::silk_cream()
            };
            div()
                .w(px(196.))
                .h(px(112.))
                .p_3()
                .flex()
                .flex_col()
                .justify_between()
                .rounded(px(18.))
                .bg(rgb(swatch.color))
                .border_1()
                .border_color(rgba(0xFFFFFF29))
                .shadow_md()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .text_color(fg)
                        .child(
                            div()
                                .font_family("Georgia")
                                .text_size(px(17.))
                                .font_weight(gpui::FontWeight::BOLD)
                                .child(swatch.name),
                        )
                        .child(div().text_size(px(10.)).opacity(0.82).child(swatch.role)),
                )
                .child(
                    div()
                        .font_family("JetBrains Mono")
                        .text_size(px(11.))
                        .text_color(fg)
                        .child(swatch.hex),
                )
        }))
}

/// 默认键绑定动作的中文翻译映射
fn default_binding_action_cn(action: &str) -> String {
    if action.starts_with("CopyTo") {
        return action.replace("CopyTo", "复制到").replace("Clipboard", "剪贴板").replace("PrimarySelection", "主选区");
    }
    if action.starts_with("PasteFrom") {
        return action.replace("PasteFrom", "从...粘贴").replace("Clipboard", "剪贴板").replace("PrimarySelection", "主选区");
    }
    action
        .replace("SpawnTab", "新建标签页")
        .replace("SpawnWindow", "新建窗口")
        .replace("CloseCurrentTab", "关闭当前标签页")
        .replace("ReloadConfiguration", "重载配置")
        .replace("ShowDebugOverlay", "显示调试覆盖层")
        .replace("ActivateCommandPalette", "激活命令面板")
        .replace("ActivateCopyMode", "激活复制模式")
        .replace("CharSelect", "字符选择")
        .replace("QuickSelect", "快速选择")
        .replace("Search", "搜索")
        .replace("ClearScrollback", "清除回滚缓冲")
        .replace("TogglePaneZoomState", "切换面板缩放状态")
        .replace("ToggleFullScreen", "切换全屏")
        .replace("DecreaseFontSize", "减小字体")
        .replace("IncreaseFontSize", "增大字体")
        .replace("ResetFontSize", "重置字体大小")
        .replace("ActivateTabRelative(-1)", "激活相对标签页(-1)")
        .replace("ActivateTabRelative(1)", "激活相对标签页(1)")
        .replace("MoveTabRelative(-1)", "移动相对标签页(-1)")
        .replace("MoveTabRelative(1)", "移动相对标签页(1)")
        .replace("ScrollByPage(-1)", "按页滚动(-1)")
        .replace("ScrollByPage(1)", "按页滚动(1)")
        .replace("ActivatePaneDirection 'Left'", "激活面板方向 '左'")
        .replace("ActivatePaneDirection 'Right'", "激活面板方向 '右'")
        .replace("ActivatePaneDirection 'Up'", "激活面板方向 '上'")
        .replace("ActivatePaneDirection 'Down'", "激活面板方向 '下'")
}

/// `#rrggbb[aa]` → GPUI 颜色；非法输入回退黑色
fn hex_rgb(s: &str) -> Rgba {
    let hex: String = s.trim_start_matches('#').chars().take(6).collect();
    rgb(u32::from_str_radix(&hex, 16).unwrap_or(0))
}

#[derive(Clone, Copy, PartialEq)]
enum SliderDrag {
    FontSize,
    LineHeight,
    Opacity,
}

fn main() {
    // 单实例守卫 + 跳页唤起（金鱼盲审条件二，人类已拍板修实现）：端口占用 =
    // 已有实例运行，把 `--page=N` 目标页发给它后退出；首实例持有监听器，
    // 由 ConfigUi 的后台线程收页码并切换左侧分组。
    let cli_page = parse_cli_page();
    let single_instance = match std::net::TcpListener::bind(("127.0.0.1", 43117)) {
        Ok(listener) => listener,
        Err(_) => {
            notify_running_instance(cli_page);
            return;
        }
    };

    // GUI 唯一读写目标：exe 同目录的 orca-config.lua。
    // 永不触碰用户 HOME 下的 .wezterm.lua；首次启动在此处写一份 wezterm 默认 config，
    // 之后所有改动都落在这个文件，由主程序启动时优先加载（见 config::load_with_overrides）。
    let config_path = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("orca-config.lua")));
    let config_path = match config_path {
        Some(p) => p,
        None => {
            eprintln!("无法确定当前 exe 所在目录");
            return;
        }
    };
    if !config_path.exists() {
        // 写一份与 wezterm 主程序启动时自动生成的 .wezterm.lua 模板等价的"空 config"
        if let Err(e) = std::fs::write(
            &config_path,
            "local wezterm = require 'wezterm'\n\
             local config = wezterm.config_builder()\n\
             \n\
             return config\n",
        ) {
            eprintln!("无法创建 {}：{e}", config_path.display());
            return;
        }
    }

    // 后台线程接收第二实例的跳页请求：读一行 "page N"（对端写完即断开），
    // 经 smol channel 桥接进 UI（与 start_file_watcher 同一范式）。
    let (page_tx, page_rx) = smol::channel::unbounded::<usize>();
    // 冷启动直达页：bind 成功＝首实例，CLI 的 --page=N 经同一通道注入
    //（此前 Ok 分支丢弃 cli_page，冷启动引导落错页——金鱼盲审 P1）。
    // 无参数时为 0＝首页，行为不变。
    let _ = page_tx.try_send(cli_page);
    std::thread::spawn(move || {
        use std::io::Read as _;
        for stream in single_instance.incoming() {
            let mut stream = match stream {
                Ok(s) => s,
                Err(_) => continue,
            };
            // 读超时防杂散连接挂住 accept 循环：正常对端写完即断开，
            // 超时按无跳页请求丢弃本次连接。
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let mut buf = String::new();
            if stream.read_to_string(&mut buf).is_ok()
                && let Some(rest) = buf.trim().strip_prefix("page ")
                && let Ok(page) = rest.trim().parse::<usize>()
            {
                let _ = page_tx.try_send(page);
            }
        }
    });
    let _ = gpui_platform::application().run(|cx: &mut App| {
        bind_input_keys(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-q", Quit, None),
            // Tab/Shift+Tab 在输入框间切换焦点(TextInput 自带 track_focus,
            // 自动注册为 tab stop,序列=当前页渲染顺序)
            KeyBinding::new("tab", MoveFocusNext, None),
            KeyBinding::new("shift-tab", MoveFocusPrev, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());

        // Load icon (gpui WindowOptions.icon is X11-only; we set Win32 HWND icon after open)
        let icon_data = include_bytes!("../../assets/icon/terminal.png");
        let icon_image = image::load_from_memory(icon_data).ok().map(|img| img.to_rgba8());

        let bounds = Bounds::centered(None, size(px(1400.), px(900.)), cx);
        // GPUI 0.3 起 open_window 返回 Task<Result<..>>，须 spawn 后 await；
        // 与上游 zed / gpui_platform 示例一致：失败打日志后退出。
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("orca-term 配置".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            // GPUI 0.3 的 open_window 闭包签名要求 'static，须 move 接管 icon_image
            move |window, cx| {
                if let Some(rgba) = icon_image.as_ref() {
                    set_window_icon(window, rgba);
                }
                cx.new(|cx| ConfigUi::new(config_path, page_rx, cx))
            },
        );
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                eprintln!("orca-term-config-ui: failed to open window: {error:?}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

/// 解析 `--page=N` / `--page N` 启动参数：缺省 0＝首页「字体与光标」；
/// 非法值一律回退 0（不因坏参数拒绝启动）。
fn parse_cli_page() -> usize {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if let Some(v) = arg.strip_prefix("--page=") {
            return v.parse().unwrap_or(0);
        }
        if arg == "--page" {
            return args.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    0
}

/// 已有实例在运行：把目标页码发给它（由其后台线程切换分组）后退出。
/// 发送端写完立即断开，接收端按 EOF 结束本次读取。
fn notify_running_instance(page: usize) {
    if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", 43117)) {
        use std::io::Write as _;
        let _ = stream.write_all(format!("page {page}\n").as_bytes());
    }
}

struct ConfigUi {
    path: PathBuf,
    file_text: String,
    snapshot: serde_json::Value,
    error: Option<String>,
    selected_group: usize,
    dirty: usize,
    form: FormState,
    /// 字体族下拉是否展开
    font_family_open: bool,
    /// 基线快照：始终是 wezterm 出厂默认，供 to_lua 做「仅发射非默认字段」diff
    /// （新文件格式无标记区概念，整文件就是 GUI 自身输出；与默认比对即可）。
    baseline: serde_json::Value,
    dragging_slider: Option<SliderDrag>,
    font_size_bounds: widgets::SharedBounds,
    line_height_bounds: widgets::SharedBounds,
    opacity_bounds: widgets::SharedBounds,
    /// 注册表文本输入项（下标=SETTINGS 下标）：Int/Float/Str/List 类设置共用
    setting_inputs: Vec<Option<Entity<TextInput>>>,
    color_scheme_input: Option<Entity<TextInput>>,
    scheme_search: Option<Entity<TextInput>>,
    scheme_filter: String,
    /// 精选方案（按精选目录顺序），供「精选」视图使用
    schemes: Vec<SchemeInfo>,
    /// 全部内置方案（精选方案已套用中文名与说明），供「全部方案」视图与搜索使用
    all_schemes: Vec<SchemeInfo>,
    /// 配色页是否显示全部内置方案；默认是，恢复「打开就能看到很多方案」的浏览体验，
    /// 「精选」作为可选筛选保留。
    show_all_schemes: bool,
    /// 收藏 + 最近使用状态（exe 同目录 orca-ui-state.json）
    scheme_prefs: SchemePrefs,
    // 组6 键绑定
    bindings: Vec<Binding>,
    key_search: Option<Entity<TextInput>>,
    key_filter: String,
    selected_binding: Option<usize>,
    /// 高亮选中的默认键位行（keybinds::DEFAULT_BINDINGS 下标），
    /// 与 selected_binding 互斥
    selected_default: Option<usize>,
    /// 键位列表滚动句柄：选动作标签后自动滚到对应行
    keys_list_scroll: UniformListScrollHandle,
    edit_mods_input: Option<Entity<TextInput>>,
    edit_key_input: Option<Entity<TextInput>>,
    /// 第一步选中的动作（EDITABLE_ACTIONS 下标）；None=未选
    edit_action: Option<usize>,
    /// 选中绑定的动作不在快捷清单时的暂存（动作名, 参数）——未点选任何
    /// 清单动作前，「应用绑定」原样保留它，避免静默改写动作
    custom_action: Option<(String, String)>,
    capture_mode: bool,
    // 组7 SSH 连接
    ssh_conns: Vec<SshConnection>,
    baseline_ssh_conns: Vec<SshConnection>,
    selected_ssh: Option<usize>,
    ssh_name_input: Option<Entity<TextInput>>,
    ssh_host_input: Option<Entity<TextInput>>,
    ssh_port_input: Option<Entity<TextInput>>,
    ssh_user_input: Option<Entity<TextInput>>,
    ssh_key_input: Option<Entity<TextInput>>,
    ssh_cmd_input: Option<Entity<TextInput>>,
    //「SFTP 命令」草案:点标签栏 SFTP 按钮时对该连接执行的外部工具命令
    ssh_sftp_input: Option<Entity<TextInput>>,
    // 组3 标签栏页「发送指令列表」（U+E6E4 弹层菜单）：结构化列表不走
    // settings 注册表（与 ssh_conns 同一取舍），reload 时从快照解析、
    // save 时专项发射 config.tab_button_commands
    tab_cmds: Vec<TabButtonCommand>,
    baseline_tab_cmds: Vec<TabButtonCommand>,
    selected_tab_cmd: Option<usize>,
    tab_cmd_label_input: Option<Entity<TextInput>>,
    tab_cmd_command_input: Option<Entity<TextInput>>,
    // 外部修改检测（配置文件仍可能被外部工具改动,保护未保存的表单改动）
    external_changed: bool,
    foreground_input: Option<Entity<TextInput>>,
    background_input: Option<Entity<TextInput>>,
    cursor_color_input: Option<Entity<TextInput>>,
    padding_left_input: Option<Entity<TextInput>>,
    padding_right_input: Option<Entity<TextInput>>,
    padding_top_input: Option<Entity<TextInput>>,
    padding_bottom_input: Option<Entity<TextInput>>,
    default_prog_input: Option<Entity<TextInput>>,
}

impl ConfigUi {
    fn new(path: PathBuf, page_rx: smol::channel::Receiver<usize>, cx: &mut Context<Self>) -> Self {
        // 基线 = wezterm 出厂默认；只有与默认不同的字段会被写回文件，避免每次都把全表 dump 出来
        let baseline = load_default_snapshot();
        let form = FormState::from_snapshot(&baseline, &baseline);
        let mut s = Self {
            path,
            file_text: String::new(),
            snapshot: baseline.clone(),
            error: None,
            selected_group: 0,
            dirty: 0,
            form,
            baseline,
            font_family_open: false,
            dragging_slider: None,
            font_size_bounds: Default::default(),
            line_height_bounds: Default::default(),
            opacity_bounds: Default::default(),
            setting_inputs: (0..SETTINGS.len()).map(|_| None).collect(),
            color_scheme_input: None,
            scheme_search: None,
            scheme_filter: String::new(),
            schemes: curated_schemes(),
            all_schemes: catalog_schemes(),
            show_all_schemes: true,
            scheme_prefs: default_state_path()
                .map(|p| SchemePrefs::load(&p))
                .unwrap_or_default(),
            bindings: vec![],
            key_search: None,
            key_filter: String::new(),
            selected_binding: None,
            selected_default: None,
            keys_list_scroll: UniformListScrollHandle::new(),
            edit_mods_input: None,
            edit_key_input: None,
            edit_action: None,
            custom_action: None,
            capture_mode: false,
            ssh_conns: vec![],
            baseline_ssh_conns: vec![],
            selected_ssh: None,
            ssh_name_input: None,
            ssh_host_input: None,
            ssh_port_input: None,
            ssh_user_input: None,
            ssh_key_input: None,
            ssh_cmd_input: None,
            ssh_sftp_input: None,
            tab_cmds: vec![],
            baseline_tab_cmds: vec![],
            selected_tab_cmd: None,
            tab_cmd_label_input: None,
            tab_cmd_command_input: None,
            external_changed: false,
            foreground_input: None,
            background_input: None,
            cursor_color_input: None,
            padding_left_input: None,
            padding_right_input: None,
            padding_top_input: None,
            padding_bottom_input: None,
            default_prog_input: None,
        };
        s.reload_from_disk(cx);
        s.start_file_watcher(cx);
        s.start_page_listener(page_rx, cx);
        s
    }

    /// notify 监听配置文件（防抖 2s）：无未保存改动时自动重载，
    /// 有未保存改动则只亮出冲突横幅，由用户决定取舍。
    fn start_file_watcher(&mut self, cx: &mut Context<Self>) {
        let cfg = self.path.clone();
        let (tx, rx) = smol::channel::unbounded::<()>();
        std::thread::spawn(move || {
            let (wtx, wrx) = std::sync::mpsc::channel();
            let target = cfg
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));
            let watch_file = cfg.clone();
            let mut watcher = notify::recommended_watcher(
                move |res: Result<notify::Event, notify::Error>| {
                    if let Ok(ev) = res {
                        if ev.paths.iter().any(|p| *p == watch_file) {
                            let _ = wtx.send(());
                        }
                    }
                },
            )
            .ok();
            if let Some(w) = watcher.as_mut() {
                let _ = w.watch(&target, notify::RecursiveMode::NonRecursive);
            }
            for _ in wrx {
                let _ = tx.try_send(());
            }
        });
        cx.spawn(async move |this, cx| loop {
            if rx.recv().await.is_err() {
                break;
            }
            // ponytail: 固定 2s 防抖窗口，编辑器多次落盘合并为一次刷新
            while rx.try_recv().is_ok() {}
            smol::Timer::after(std::time::Duration::from_secs(2)).await;
            while rx.try_recv().is_ok() {}
            let ok = this.update(cx, |s, cx| {
                if s.dirty > 0 {
                    s.external_changed = true;
                } else {
                    s.reload_from_disk(cx);
                }
                cx.notify();
            });
            if ok.is_err() {
                break;
            }
        })
        .detach();
    }

    /// 接收第二实例的「跳页」请求（单实例唤起，金鱼盲审条件二）：与
    /// start_file_watcher 同一 smol channel + cx.spawn 桥接范式，收到合法
    /// 页码即切换左侧分组（如主程序空列表引导发出的 3＝标签栏页）。
    fn start_page_listener(&mut self, rx: smol::channel::Receiver<usize>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            let page = match rx.recv().await {
                Ok(page) => page,
                Err(_) => break,
            };
            let ok = this.update(cx, |s, cx| {
                if page < GROUPS.len() {
                    s.selected_group = page;
                }
                cx.notify();
            });
            if ok.is_err() {
                break;
            }
        })
        .detach();
    }

    /// 控件←表单 单向刷新：每次 reload/reset 后把 TextInput 内容设为表单当前值。
    fn sync_inputs(&mut self, cx: &mut Context<Self>) {
        if self.color_scheme_input.is_none() {
            self.color_scheme_input = Some(cx.new(|cx| TextInput::new("Catppuccin Mocha", cx)));
            self.scheme_search = Some(cx.new(|cx| TextInput::new("搜索配色方案…", cx)));
            self.key_search = Some(cx.new(|cx| TextInput::new("搜索键位/动作…", cx)));
            self.edit_mods_input = Some(cx.new(|cx| TextInput::new("CTRL|SHIFT", cx)));
            self.edit_key_input = Some(cx.new(|cx| TextInput::new("c", cx)));
            self.foreground_input = Some(cx.new(|cx| TextInput::new("#ffffff", cx)));
            self.background_input = Some(cx.new(|cx| TextInput::new("#000000", cx)));
            self.cursor_color_input = Some(cx.new(|cx| TextInput::new("#ffffff", cx)));
            self.padding_left_input = Some(cx.new(|cx| TextInput::new("8", cx)));
            self.padding_right_input = Some(cx.new(|cx| TextInput::new("8", cx)));
            self.padding_top_input = Some(cx.new(|cx| TextInput::new("4", cx)));
            self.padding_bottom_input = Some(cx.new(|cx| TextInput::new("4", cx)));
            // 首次创建占位符仅为输入提示；form.default_prog 已由 reload_from_disk
            // 从磁盘配置或出厂默认加载，此处若硬编码覆写会把 pwsh 7 等用户设置
            // 冲成 PS 5.1，导致「只改字体保存一次」就丢默认 shell。实际内容
            // 由本函数末尾的统一回填（set_input）写入。
            self.default_prog_input = Some(cx.new(|cx| TextInput::new("如 pwsh.exe 或完整路径", cx)));
            self.ssh_name_input = Some(cx.new(|cx| TextInput::new("", cx)));
            self.ssh_host_input = Some(cx.new(|cx| TextInput::new("", cx)));
            self.ssh_port_input = Some(cx.new(|cx| TextInput::new("22", cx)));
            self.ssh_user_input = Some(cx.new(|cx| TextInput::new("", cx)));
            self.ssh_key_input = Some(cx.new(|cx| TextInput::new("", cx)));
            self.ssh_cmd_input = Some(cx.new(|cx| TextInput::new("", cx)));
            self.ssh_sftp_input = Some(cx.new(|cx| TextInput::new("", cx)));
            // 发送指令列表草案输入框：同 SSH 输入框=暂存区，点按钮才收集
            self.tab_cmd_label_input = Some(cx.new(|cx| TextInput::new("如：清理屏幕", cx)));
            self.tab_cmd_command_input = Some(cx.new(|cx| TextInput::new("如：clear", cx)));

            // 配色组：宽松校验——空串=清除覆盖，其余原样接受（含 scheme 名称与 #十六进制）
            if let Some(e) = self.color_scheme_input.clone() {
                let derived = [
                    self.foreground_input.clone(),
                    self.background_input.clone(),
                    self.cursor_color_input.clone(),
                ];
                observe_input(&e, cx, move |this, s, cx| {
                    if this.form.color_scheme != s {
                        this.form.color_scheme = s.to_string();
                        // 换方案后，旧方案解析出的调色板不再成立：清空派生色及其输入框。
                        // 否则它们会作为 colors 覆盖随保存发射，把旧方案的配色钉在新方案上。
                        this.form.foreground.clear();
                        this.form.background.clear();
                        this.form.cursor_bg.clear();
                        for slot in &derived {
                            if let Some(e) = slot {
                                e.update(cx, |i, _| i.content = "".into());
                            }
                        }
                        this.dirty += 1;
                    }
                });
            }
            // 方案网格搜索框：只改过滤词，不触碰表单与 dirty
            if let Some(e) = self.scheme_search.clone() {
                observe_input(&e, cx, |this, s, _| this.scheme_filter = s.to_lowercase());
            }
            if let Some(e) = self.key_search.clone() {
                observe_input(&e, cx, |this, s, _| this.key_filter = s.to_lowercase());
            }
            if let Some(e) = self.foreground_input.clone() {
                observe_input(&e, cx, |this, s, _| {
                    if this.form.foreground != s {
                        this.form.foreground = s.to_string();
                        this.dirty += 1;
                    }
                });
            }
            if let Some(e) = self.background_input.clone() {
                observe_input(&e, cx, |this, s, _| {
                    if this.form.background != s {
                        this.form.background = s.to_string();
                        this.dirty += 1;
                    }
                });
            }
            if let Some(e) = self.cursor_color_input.clone() {
                observe_input(&e, cx, |this, s, _| {
                    if this.form.cursor_bg != s {
                        this.form.cursor_bg = s.to_string();
                        this.dirty += 1;
                    }
                });
            }
            for (entity, slot) in [
                (&self.padding_left_input, 0usize),
                (&self.padding_right_input, 1),
                (&self.padding_top_input, 2),
                (&self.padding_bottom_input, 3),
            ] {
                if let Some(e) = entity.clone() {
                    observe_input(&e, cx, move |this, s, _| {
                        if let Ok(v) = s.parse::<i64>() {
                            let target = match slot {
                                0 => &mut this.form.padding_left,
                                1 => &mut this.form.padding_right,
                                2 => &mut this.form.padding_top,
                                _ => &mut this.form.padding_bottom,
                            };
                            if *target != v {
                                *target = v;
                                this.dirty += 1;
                            }
                        }
                    });
                }
            }
            if let Some(e) = self.default_prog_input.clone() {
                observe_input(&e, cx, |this, s, _| {
                    let v: Vec<String> =
                        s.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
                    let v = (!v.is_empty()).then_some(v);
                    if this.form.default_prog != v {
                        this.form.default_prog = v;
                        this.dirty += 1;
                    }
                });
            }
            // SSH 输入框 = 草案暂存区：不实时写回 SshConnection，仅触发重绘
            // （私钥路径「文件存在」指示器），点「添加连接」/「应用修改」或保存时自动收集。
            for entity in [
                &self.ssh_name_input,
                &self.ssh_host_input,
                &self.ssh_port_input,
                &self.ssh_user_input,
                &self.ssh_key_input,
                &self.ssh_cmd_input,
                &self.ssh_sftp_input,
                &self.tab_cmd_label_input,
                &self.tab_cmd_command_input,
            ] {
                if let Some(e) = entity.clone() {
                    observe_input(&e, cx, |_, _, cx| cx.notify());
                }
            }
        }
        // 注册表文本输入项（Int/Float/Str/List）：懒创建 + 挂观察者 + 内容回填
        for idx in 0..SETTINGS.len() {
            if !setting_kind_needs_input(SETTINGS[idx].kind) {
                continue;
            }
            if self.setting_inputs[idx].is_none() {
                let e = cx.new(|cx| TextInput::new("", cx));
                observe_input(&e, cx, move |this, s, _| this.apply_setting_input(idx, s));
                self.setting_inputs[idx] = Some(e);
            }
            let text = self.setting_input_text(idx);
            self.set_input(&self.setting_inputs[idx], &text, cx);
        }
        self.set_input(&self.color_scheme_input, &self.form.color_scheme, cx);
        self.set_input(&self.foreground_input, &self.form.foreground, cx);
        self.set_input(&self.background_input, &self.form.background, cx);
        self.set_input(&self.cursor_color_input, &self.form.cursor_bg, cx);
        self.set_input(&self.padding_left_input, &self.form.padding_left.to_string(), cx);
        self.set_input(&self.padding_right_input, &self.form.padding_right.to_string(), cx);
        self.set_input(&self.padding_top_input, &self.form.padding_top.to_string(), cx);
        self.set_input(&self.padding_bottom_input, &self.form.padding_bottom.to_string(), cx);
        self.set_input(
            &self.default_prog_input,
            &self.form.default_prog.as_ref().map(|v| v.join(", ")).unwrap_or_default(),
            cx,
        );
        // SSH：重载后默认选中第一条并回填（无连接则清空编辑器）
        if self.selected_ssh.is_none() && !self.ssh_conns.is_empty() {
            self.selected_ssh = Some(0);
        }
        match self.selected_ssh.and_then(|i| self.ssh_conns.get(i).cloned()) {
            Some(c) => {
                self.set_input(&self.ssh_name_input, &c.name, cx);
                self.set_input(&self.ssh_host_input, &c.host, cx);
                self.set_input(&self.ssh_port_input, &c.port.to_string(), cx);
                self.set_input(&self.ssh_user_input, &c.username, cx);
                self.set_input(&self.ssh_key_input, &c.key_path, cx);
                self.set_input(&self.ssh_cmd_input, &c.initial_command, cx);
                self.set_input(&self.ssh_sftp_input, &c.sftp_command, cx);
            }
            None => {
                for e in [
                    &self.ssh_name_input,
                    &self.ssh_host_input,
                    &self.ssh_port_input,
                    &self.ssh_user_input,
                    &self.ssh_key_input,
                    &self.ssh_cmd_input,
                    &self.ssh_sftp_input,
                ] {
                    self.set_input(e, "", cx);
                }
            }
        }
        // 键绑定编辑录入框：禁用态跟随「是否已选动作」。首次创建时未选动作 →
        // 禁用（流程起点是选动作标签）；外部重载后按当前选中状态复原——
        // reload 不重置 edit_action/custom_action，此处取值与渲染层 no_action 一致。
        let no_action = self.edit_action.is_none() && self.custom_action.is_none();
        self.set_input_disabled(&self.edit_mods_input, no_action, cx);
        self.set_input_disabled(&self.edit_key_input, no_action, cx);
    }

    fn set_input(&self, e: &Option<Entity<TextInput>>, val: &str, cx: &mut Context<Self>) {
        if let Some(e) = e {
            e.update(cx, |i, cx| i.set_content(val, cx));
        }
    }

    /// 设置输入框禁用态（配合 TextInput::set_disabled）：禁用时不可聚焦/不可输入。
    fn set_input_disabled(
        &self,
        e: &Option<Entity<TextInput>>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(e) = e {
            e.update(cx, |i, _| i.set_disabled(disabled));
        }
    }

    fn reload_from_disk(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        let path = self.path.clone();
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                self.file_text = text.clone();
            }
            Err(_) => {
                self.file_text.clear();
            }
        }
        match load_from_source(&self.file_text, &path) {
            Ok(loaded) => {
                self.snapshot = config_to_json(&loaded.config);
                if self.snapshot.is_null() {
                    self.snapshot = serde_json::json!({});
                }
            }
            Err(e) => {
                self.error = Some(fmt_load_error(&e));
                self.snapshot = serde_json::json!({});
            }
        }
        self.form = FormState::from_snapshot(&self.snapshot, &self.baseline);
        self.bindings = keybinds::parse_bindings(&self.snapshot);
        self.selected_binding = None;
        self.selected_default = None;
        self.ssh_conns = ssh::parse_ssh_domains(&self.snapshot);
        self.baseline_ssh_conns = self.ssh_conns.clone();
        self.selected_ssh = None;
        self.tab_cmds = tab_commands::parse_tab_button_commands(&self.snapshot);
        self.baseline_tab_cmds = self.tab_cmds.clone();
        self.selected_tab_cmd = None;
        // 伪设置项「标签页按颜色区分」读回：状态只体现在发射的 Lua 文本里
        //（JSON 快照无此字段）。配置里没有任何标记（全新/历史遗留）时默认**开**
        //——该功能的预期是开箱即见，用户可在标签栏页显式关闭（off 标记）。
        let tab_colors = ssh::detect_tab_colors(&self.file_text).unwrap_or(true);
        if let Some(idx) = settings::index(settings::TAB_COLOR_DISTINCT_KEY) {
            self.form.scalars.set_bool(idx, tab_colors);
        }
        self.sync_inputs(cx);
    }

    /// 保存前自动提交所有编辑器草案：用户改了 SSH 连接 / 发送指令 / 键位后
    /// 没点「应用修改」/「应用绑定」就直接「保存并关闭」，此处兜底把草案
    /// 写回对应数据结构，确保落盘的是用户看到的内容，绝不静默丢改动。
    /// 校验失败（空指令、非法修饰键等）在顶部错误横幅给出原因并中止保存，
    /// 返回 false；全部提交成功返回 true。
    fn commit_pending_drafts(&mut self, cx: &mut Context<Self>) -> bool {
        // ---- SSH 连接编辑器 ----
        if let Some(i) = self.selected_ssh {
            if i < self.ssh_conns.len() {
                // 编辑已有连接：草案直接写回选中条目
                let draft = self.ssh_conn_from_editor(cx);
                self.ssh_conns[i] = draft;
                self.dirty += 1;
            }
        } else {
            // 新建草案：只要有内容字段非空就入列；全空（新建后未填）则跳过
            let nonempty =
                |cx: &App, slot: &Option<Entity<TextInput>>| -> bool {
                    slot.as_ref()
                        .map(|e| !e.read(cx).content.trim().is_empty())
                        .unwrap_or(false)
                };
            let has_content = nonempty(cx, &self.ssh_name_input)
                || nonempty(cx, &self.ssh_host_input)
                || nonempty(cx, &self.ssh_user_input)
                || nonempty(cx, &self.ssh_key_input)
                || nonempty(cx, &self.ssh_cmd_input)
                || nonempty(cx, &self.ssh_sftp_input);
            if has_content {
                let draft = self.ssh_conn_from_editor(cx);
                self.ssh_conns.push(draft);
                self.dirty += 1;
            }
        }

        // ---- 发送指令编辑器 ----
        if let Some(i) = self.selected_tab_cmd {
            if i < self.tab_cmds.len() {
                match self.tab_cmd_from_editor(cx) {
                    Some(cmd) => {
                        self.tab_cmds[i] = cmd;
                        self.dirty += 1;
                    }
                    None => {
                        self.error = Some("指令内容不能为空：请在「指令」框填写要发送的命令".into());
                        cx.notify();
                        return false;
                    }
                }
            }
        } else if let Some(cmd) = self.tab_cmd_from_editor(cx) {
            // 新建草案：指令非空才入列
            self.tab_cmds.push(cmd);
            self.dirty += 1;
        }

        // ---- 键位编辑器 ----
        let kb_action = self
            .custom_action
            .clone()
            .or_else(|| {
                self.edit_action.map(|idx| {
                    let (n, a, _) = EDITABLE_ACTIONS[idx];
                    (n.to_string(), a.to_string())
                })
            });
        if let Some((name, arg)) = kb_action {
            let mods_raw = self
                .edit_mods_input
                .as_ref()
                .map(|e| e.read(cx).content.to_string())
                .unwrap_or_default();
            let key_raw = self
                .edit_key_input
                .as_ref()
                .map(|e| e.read(cx).content.to_string())
                .unwrap_or_default();
            // 空输入 = 合法未绑定/删除后状态，跳过（绝不静默报错）
            if !mods_raw.trim().is_empty() || !key_raw.trim().is_empty() {
                let mods = match normalize_mods(&mods_raw) {
                    Ok(m) => m,
                    Err(token) => {
                        self.error = Some(format!(
                            "键位编辑：无法识别的修饰键「{token}」（可用 CTRL/SHIFT/ALT/SUPER，分隔符用 + 或 |，或点「录入按键」）"
                        ));
                        cx.notify();
                        return false;
                    }
                };
                let key = match normalize_key(&key_raw) {
                    Ok(k) => k,
                    Err(msg) => {
                        self.error = Some(format!("键位编辑：{msg}"));
                        cx.notify();
                        return false;
                    }
                };
                let current = (keybinds::norm_mods(&mods), key.to_lowercase());
                // 与基线相同 → 用户没改键，跳过（避免无谓 upsert / 误触发恢复默认）
                if self.keybind_baseline_combo(&name, &arg) != Some(current) {
                    // 委托 apply_binding 提交，复用其 upsert / 恢复默认 / 禁用占位语义
                    self.apply_binding(cx);
                }
            }
        }
        true
    }

    fn save(&mut self, _: &MouseDownEvent, _w: &mut Window, cx: &mut Context<Self>) {
        // 保存前自动提交编辑器草案（SSH / 发送指令 / 键位），用户无需先点
        // 「应用修改」/「应用绑定」——直接「保存并关闭」即落盘所见内容。
        // 校验失败时在顶部横幅给出原因并中止保存。
        if !self.commit_pending_drafts(cx) {
            return;
        }
        let path = self.path.clone();
        // to_lua / emit_bindings 内部会先发 `local wezterm = require 'wezterm'\n`；
        // 我们的统一头已经声明过同名 local，剥掉内层声明避免第二次 `local config` shadow 掉 builder。
        let strip_wezterm_require = |s: &str| -> String {
            s.replace("local wezterm = require 'wezterm'\n", "")
        };
        let mut body = strip_wezterm_require(&self.form.to_lua(&self.baseline));
        // 颜色字段校验：非空时必须是 #RGB/#RRGGBB/#RRGGBBAA 三种十六进制形式。
        // 非法颜色会随 colors 块发射，主程序整个配置加载失败——「保存成功但
        // 终端报错」比保存失败更坑，必须当场拦下。
        for (label, v) in [
            ("前景色", self.form.foreground.trim()),
            ("背景色", self.form.background.trim()),
            ("光标色", self.form.cursor_bg.trim()),
        ] {
            if v.is_empty() || is_valid_color(v) {
                continue;
            }
            self.error = Some(format!(
                "{label}「{v}」格式无效：应为 #RRGGBB（或 #RGB / #RRGGBBAA），留空表示跟随配色方案"
            ));
            cx.notify();
            return;
        }
        // 键绑定：与出厂默认不同才发射。文件是全量重建的，「与上次保存相同」不是跳过理由，
        // 否则后续任何不改键位的保存都会把已有的 config.keys 块抹掉（曾因此在 ssh_domains 上丢过连接）。
        if !bindings_equal(&self.bindings, &keybinds::parse_bindings(&self.baseline)) {
            body.push_str(&strip_wezterm_require(&keybinds::emit_bindings(
                &self.bindings,
            )));
        }
        // SSH 连接：非空即发射（同上，全量重建下按「是否有变化」跳过会丢块）；
        // 清空列表 = 从配置中移除，靠不发射自然完成。校验失败中止保存。
        if !self.ssh_conns.is_empty() {
            if let Err(msg) = ssh::validate(&self.ssh_conns) {
                self.error = Some(msg);
                cx.notify();
                return;
            }
            body.push_str(&ssh::emit_ssh_domains(&self.ssh_conns));
        }
        // 启动菜单（"+"左右键弹出）：由 SSH 连接列表派生，保存时始终重写保持同步；
        // 传当前表单的 default_prog 作为 pwsh 探测的最终证据（绿色版 pwsh 不在
        // PATH/ProgramFiles 里，见 config-ui-core ssh::resolve_pwsh）
        body.push_str(&ssh::emit_launch_menu(
            &self.ssh_conns,
            self.form.default_prog.as_deref(),
        ));
        // 发送指令列表：非空即发射（全量重建下按「是否有变化」跳过会丢块，
        // 同 ssh_domains 教训）；清空列表 = 不发射 = 从配置中移除该键。
        body.push_str(&tab_commands::emit_tab_button_commands(&self.tab_cmds));
        // format-tab-title：「标签页按颜色区分」开=彩色版（激活 tab 按主题
        // ANSI 亮色六色循环着色），关=普通版。始终发射：整文件重写后回调必须
        // 仍在，且关态会自然替换掉旧的彩色标记。
        let tab_colors = settings::index(settings::TAB_COLOR_DISTINCT_KEY)
            .map(|idx| self.form.scalars.bool_at(idx))
            .unwrap_or(false);
        body.push_str(&ssh::emit_format_tab_title(tab_colors));
        let text = format!(
            "local wezterm = require 'wezterm'\nlocal config = wezterm.config_builder()\n\n{body}return config\n"
        );
        // 保存前真实加载链回读校验（兜底防线）：任何发射块产生非法 Lua 都会
        // 让主程序整份配置加载失败——「保存成功但终端报错比保存失败更坑」，
        // 与上方颜色字段同标准。失败即中止写盘。
        if let Err(e) = load_from_source(&text, &path) {
            self.error = Some(format!("配置校验失败，已取消保存：{}", fmt_load_error(&e)));
            cx.notify();
            return;
        }
        match std::fs::write(&path, text.as_bytes()) {
            Ok(_) => {
                self.file_text = text;
                self.dirty = 0;
                self.reload_from_disk(cx);
                cx.quit();
            }
            Err(e) => self.error = Some(format!("写入失败：{e}")),
        }
        cx.notify();
    }

    fn reset(&mut self, _: &MouseDownEvent, _w: &mut Window, cx: &mut Context<Self>) {
        // 放弃改动 = 丢弃未保存修改并关闭窗口(不写文件,与「保存并关闭」对称)。
        // 旧实现只从磁盘重载表单,在加载失败/无改动场景肉眼无变化,像点了没反应。
        cx.quit();
    }

    fn set_slider_value(&mut self, drag: SliderDrag, x: Pixels, cx: &mut Context<Self>) {
        let (slot, min, max, idx) = match drag {
            SliderDrag::FontSize => (
                &self.font_size_bounds,
                SLIDER_MIN,
                SLIDER_MAX,
                settings::index("font_size").unwrap(),
            ),
            SliderDrag::LineHeight => (
                &self.line_height_bounds,
                LINE_HEIGHT_MIN,
                LINE_HEIGHT_MAX,
                settings::index("line_height").unwrap(),
            ),
            SliderDrag::Opacity => (
                &self.opacity_bounds,
                OPACITY_MIN,
                OPACITY_MAX,
                settings::index("window_background_opacity").unwrap(),
            ),
        };
        let v = widgets::slider_value_at(slot, x, min, max) as f64;
        // ponytail: f32 滑条坐标转 f64 会带噪声（如 13.223226...），统一保留两位小数
        let v = (v * 100.0).round() / 100.0;
        if (self.form.scalars.float_at(idx) - v).abs() > 1e-6 {
            self.form.scalars.set_float(idx, v);
            self.dirty += 1;
            cx.notify();
        }
    }

    fn slider_down(
        &mut self,
        drag: SliderDrag,
        e: &MouseDownEvent,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dragging_slider = Some(drag);
        self.set_slider_value(drag, e.position.x, cx);
    }

    fn slider_move(
        &mut self,
        drag: SliderDrag,
        e: &MouseMoveEvent,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(d) = self.dragging_slider {
            if d == drag {
                self.set_slider_value(d, e.position.x, cx);
            }
        }
    }

    fn slider_up(&mut self, _: &MouseUpEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.dragging_slider = None;
        cx.notify();
    }

    fn nav_to(&mut self, i: usize, _: &MouseDownEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.selected_group = i;
        cx.notify();
    }

    fn render_action_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .h(px(72.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .px(px(24.))
            .bg(theme::bg_base())
            .border_b_1()
            .border_color(theme::border_on_dark())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(38.))
                            .rounded_full()
                            .bg(theme::silk_cream())
                            .border_1()
                            .border_color(theme::bg_soft())
                            .shadow_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_family("Georgia")
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_size(px(19.))
                            .text_color(theme::velvet_ink())
                            .child("O"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::fg_on_dark())
                                    .child("orca-term 配置编辑器"),
                            )
                            .child(
                                div()
                                    .font_family("Georgia")
                                    .text_size(px(10.))
                                    .text_color(theme::fg_on_dark_dim())
                                    .child("ORCA SILK · 奶油色卡主题"),
                            ),
                    )
                    .when(self.dirty > 0, |d| {
                        d.child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(theme::vermilion())
                                .text_color(theme::silk_cream())
                                .text_size(px(11.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("● 未保存"),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .id("btn-reset")
                            .px(px(18.))
                            .py_2()
                            .rounded_full()
                            .bg(theme::surface_on_dark())
                            .border_1()
                            .border_color(theme::border_on_dark())
                            .text_color(theme::fg_on_dark())
                            .text_size(px(13.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xEBD9B62E)))
                            .child("放弃改动")
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::reset)),
                    )
                    .child(
                        div()
                            .id("btn-save")
                            .px(px(22.))
                            .py_2()
                            .rounded_full()
                            .bg(theme::fan_aqua())
                            .border_1()
                            .border_color(theme::accent_hover())
                            .shadow_md()
                            .text_color(theme::velvet_ink())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_size(px(13.))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::accent_hover()))
                            .child("保存并关闭")
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::save)),
                    ),
            )
    }

    fn render_sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .w(px(236.))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .px(px(14.))
            .py(px(18.))
            .bg(theme::bg_sidebar())
            .border_r_1()
            .border_color(theme::border_on_dark())
            .child(
                div()
                    .px_3()
                    .pb_1()
                    .text_size(px(11.))
                    .text_color(theme::fg_on_dark_dim())
                    .child("配置分组")
                    .into_any_element(),
            )
            .children(GROUPS.iter().enumerate().map(|(i, name)| {
                let is_selected = i == self.selected_group;
                // 侧栏底色就是 Velvet Ink，圆点只轮换前四个高辨识度颜色，避免第五个点隐身。
                let dot_color = theme::ORCA_PALETTE[i % 4].color;
                div()
                    .id(gpui::SharedString::from(format!("nav-{i}")))
                    .px_3()
                    .py(px(9.))
                    .rounded_full()
                    .text_size(px(13.))
                    .cursor_pointer()
                    .when(is_selected, |d| {
                        d.bg(theme::accent())
                            .text_color(theme::velvet_ink())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                    })
                    .when(!is_selected, |d| {
                        d.text_color(theme::fg_on_dark()).hover(|s| {
                            s.bg(theme::surface_on_dark()).text_color(theme::silk_cream())
                        })
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .size(px(7.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(dot_color))
                                    .when(is_selected, |d| d.border_1().border_color(theme::velvet_ink())),
                            )
                            .child(name.to_string()),
                    )
                    .on_mouse_down(MouseButton::Left, {
                        let entity = cx.entity();
                        move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                            entity.update(app, |state: &mut ConfigUi, cx| {
                                state.selected_group = i;
                                cx.notify();
                            });
                        }
                    })
            }))
            .child(
                div()
                    .mt_auto()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .pt_3()
                    .child(
                        div()
                            .px_3()
                            .font_family("Georgia")
                            .text_size(px(11.))
                            .text_color(theme::fg_on_dark_dim())
                            .child("ORCA PALETTE"),
                    )
                    .child(palette_legend())
                    .child(
                        div()
                            .px_3()
                            .pt_1()
                            .text_size(px(10.))
                            .text_color(theme::fg_on_dark_dim())
                            .child("orca-term · 基于 WezTerm (MIT)"),
                    ),
            )
    }

    fn render_content(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let group_title = GROUPS
            .get(self.selected_group)
            .copied()
            .unwrap_or("未知分组");
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .p(px(18.))
            .gap_3()
            .when(self.external_changed, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_4()
                        .py_2()
                        .rounded(px(12.))
                        .bg(theme::danger())
                        .child(
                            div().text_size(px(12.)).text_color(theme::silk_cream())
                                .child("配置文件已被外部修改，当前存在未保存的表单改动"),
                        )
                        .child(
                            div()
                                .px_3()
                                .py_1()
                                .rounded_full()
                                .bg(theme::silk_cream())
                                .text_color(theme::danger())
                                .text_size(px(12.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .child("放弃表单改动并重载")
                                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.dirty = 0;
                                    this.external_changed = false;
                                    this.reload_from_disk(cx);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .p(px(24.))
                    .rounded(px(24.))
                    .bg(theme::bg_panel())
                    .text_color(theme::fg_main())
                    .border_1()
                    .border_color(theme::silk_cream())
                    .shadow_2xl()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pb_3()
                            .mb_3()
                            .border_b_1()
                            .border_color(theme::border())
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .font_family("Georgia")
                                            .text_size(px(10.))
                                            .text_color(theme::accent_text())
                                            .child("ORCA SILK · SETTINGS"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(24.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme::fg_main())
                                            .child(group_title),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .children(theme::ORCA_PALETTE.iter().map(|swatch| {
                                        div()
                                            .w(px(22.))
                                            .h(px(10.))
                                            .rounded_full()
                                            .bg(rgb(swatch.color))
                                            .border_1()
                                            .border_color(rgba(0x48444B33))
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("config-tab-content")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .pr_1()
                            .child(self.render_tab(cx)),
                    ),
            )
    }

    fn render_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .when(self.selected_group == 0, |d| d.child(self.render_font_tab(cx)))
            .when(self.selected_group == 1, |d| d.child(self.render_color_tab(cx)))
            .when(self.selected_group == 2, |d| d.child(self.render_window_tab(cx)))
            .when(self.selected_group == 3, |d| d.child(self.render_tabbar_tab(cx)))
            .when(self.selected_group == 4, |d| d.child(self.render_startup_tab(cx)))
            .when(self.selected_group == 5, |d| d.child(self.render_setting_rows(5, cx)))
            .when(self.selected_group == 6, |d| d.child(self.render_setting_rows(6, cx)))
            .when(self.selected_group == 7, |d| d.child(self.render_keys_tab(cx)))
            .when(self.selected_group == 8, |d| d.child(self.render_ssh_tab(cx)))
            .when(self.selected_group == 9, |d| d.child(self.render_about_tab(cx)))
            .when(self.selected_group > 9, |d| d.child(div().child("未知分组")))
    }

    /// 注册表通用行渲染：按 kind 自动选控件（开关/分段选择/文本输入）。
    fn setting_row(&mut self, idx: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let spec = &SETTINGS[idx];
        let label = div()
            .w(px(180.))
            .text_size(px(13.))
            .text_color(theme::fg_main())
            .child(spec.label.to_string());
        let control: gpui::Div = match spec.kind {
            Kind::Bool => {
                let value = self.form.scalars.bool_at(idx);
                let entity = cx.entity();
                div()
                    .flex()
                    .items_center()
                    .child(toggle(spec.key, value))
                    .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                        entity.update(app, |state: &mut ConfigUi, cx| {
                            let next = !state.form.scalars.bool_at(idx);
                            state.form.scalars.set_bool(idx, next);
                            state.dirty += 1;
                            cx.notify();
                        });
                    })
            }
            Kind::Enum(opts) => {
                let current = self.form.scalars.str_at(idx).to_string();
                let entity = cx.entity();
                let key = spec.key;
                div().flex().flex_wrap().gap_1().children(opts.iter().enumerate().map(|(oi, (val, lab))| {
                    let entity = entity.clone();
                    let val = val.to_string();
                    let is_sel = current == val;
                    segment(
                        gpui::SharedString::from(format!("{key}-{oi}")),
                        lab,
                        is_sel,
                    )
                    .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                        entity.update(app, |state: &mut ConfigUi, cx| {
                            if state.form.scalars.str_at(idx) != val {
                                state.form.scalars.set_str(idx, val.clone());
                                state.dirty += 1;
                                cx.notify();
                            }
                        });
                    })
                }))
            }
            _ => div().w(px(220.)).child(self.input(&self.setting_inputs[idx])),
        };
        div().flex().items_center().gap_2().child(label).child(control)
    }

    /// 某页注册表项的通用行集合；手写滑条行的 key 跳过（font_size/line_height/opacity）。
    fn render_setting_rows(&mut self, page: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let mut col = div().flex().flex_col().gap_3();
        for idx in 0..SETTINGS.len() {
            if SETTINGS[idx].page != page || HAND_SLIDERS.contains(&SETTINGS[idx].key) {
                continue;
            }
            let row = self.setting_row(idx, cx);
            col = col.child(row);
        }
        col
    }

    /// 注册表文本输入框的显示文本。
    fn setting_input_text(&self, idx: usize) -> String {
        match SETTINGS[idx].kind {
            Kind::Int { .. } => self.form.scalars.int_at(idx).to_string(),
            Kind::Float { .. } => format!("{}", self.form.scalars.float_at(idx)),
            Kind::Str | Kind::Enum(_) => self.form.scalars.str_at(idx).to_string(),
            Kind::List => self.form.scalars.list_at(idx).join(", "),
            Kind::Bool => String::new(),
        }
    }

    /// 注册表输入内容 → 表单值：按 kind 解析并做区间校验，非法输入忽略（保留旧值）。
    fn apply_setting_input(&mut self, idx: usize, s: &str) {
        let changed = match SETTINGS[idx].kind {
            Kind::Int { min, max } => match s.trim().parse::<i64>() {
                Ok(v) if v >= min && v <= max => {
                    let diff = self.form.scalars.int_at(idx) != v;
                    if diff {
                        self.form.scalars.set_int(idx, v);
                    }
                    diff
                }
                _ => false,
            },
            Kind::Float { min, max } => match s.trim().parse::<f64>() {
                Ok(v) if v >= min && v <= max => {
                    let diff = (self.form.scalars.float_at(idx) - v).abs() > 1e-9;
                    if diff {
                        self.form.scalars.set_float(idx, v);
                    }
                    diff
                }
                _ => false,
            },
            Kind::Str => {
                let diff = self.form.scalars.str_at(idx) != s;
                if diff {
                    self.form.scalars.set_str(idx, s.to_string());
                }
                diff
            }
            Kind::List => {
                let items: Vec<String> = s
                    .split(',')
                    .map(|p| p.trim().to_string())
                    .filter(|p| !p.is_empty())
                    .collect();
                let diff = self.form.scalars.list_at(idx) != items;
                if diff {
                    self.form.scalars.set(idx, SettingValue::List(items));
                }
                diff
            }
            Kind::Bool | Kind::Enum(_) => false,
        };
        if changed {
            self.dirty += 1;
        }
    }

    /// 渲染 TextInput 视图实体本身（含 track_focus/on_mouse_down/key_context 的交互 div）。
    /// 不能只渲染 TextElement——那只是纯绘制元素，交互层不进元素树会导致焦点永远无法建立。
    fn input(&self, entity: &Option<Entity<TextInput>>) -> impl IntoElement {
        entity.clone().unwrap()
    }

    fn render_font_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let font_idx = settings::index("font_size").unwrap();
        let line_idx = settings::index("line_height").unwrap();
        div().flex().flex_col().gap_3()
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(180.)).text_size(px(13.)).text_color(theme::fg_main()).child("字体大小"))
                    .child(
                        div().flex_1()
                            .child(widgets::slider("font-size", self.form.scalars.float_at(font_idx) as f32, SLIDER_MIN, SLIDER_MAX, self.font_size_bounds.clone()))
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, w, cx| this.slider_down(SliderDrag::FontSize, e, w, cx)))
                            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| this.slider_move(SliderDrag::FontSize, e, w, cx)))
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::slider_up)),
                    )
                    .child(slider_value_box(format!("{:.1}", self.form.scalars.float_at(font_idx)))),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(180.)).text_size(px(13.)).text_color(theme::fg_main()).child("字体族"))
                    .child(
                        div().flex_1()
                            .child(widgets::font_dropdown(
                        self.form.font_family.as_deref().unwrap_or("JetBrains Mono"),
                        self.font_family_open,
                        cx.listener(|this, _: &MouseDownEvent, _, _| {
                            this.font_family_open = !this.font_family_open;
                        }),
                        cx.listener(|this, family: &String, _, _| {
                            this.form.font_family = Some(family.clone());
                            this.font_family_open = false;
                            this.dirty += 1;
                        }),
                        cx.listener(|this, _: &MouseDownEvent, _, _| {
                            this.font_family_open = false;
                        }),
                    ))),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(180.)).text_size(px(13.)).text_color(theme::fg_main()).child("行高"))
                    .child(
                        div().flex_1()
                            .child(widgets::slider("line-height", self.form.scalars.float_at(line_idx) as f32, LINE_HEIGHT_MIN, LINE_HEIGHT_MAX, self.line_height_bounds.clone()))
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, w, cx| this.slider_down(SliderDrag::LineHeight, e, w, cx)))
                            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| this.slider_move(SliderDrag::LineHeight, e, w, cx)))
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::slider_up)),
                    )
                    .child(slider_value_box(format!("{:.2}", self.form.scalars.float_at(line_idx)))),
            )
            .child(self.render_setting_rows(0, cx))
    }

    /// 网格点选方案：与 scheme 输入框观察者同语义——换方案即清空派生色，
    /// 避免旧方案调色板作为 colors 覆盖被钉在新方案上。
    fn select_scheme(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.form.color_scheme == name {
            return;
        }
        self.form.color_scheme = name.to_string();
        self.form.foreground.clear();
        self.form.background.clear();
        self.form.cursor_bg.clear();
        for slot in [&self.foreground_input, &self.background_input, &self.cursor_color_input] {
            if let Some(e) = slot {
                e.update(cx, |i, _| i.content = "".into());
            }
        }
        self.set_input(&self.color_scheme_input, name, cx);
        // 每次真正选中都记入「最近使用」，并按最近在前排序；不改配置文件。
        self.scheme_prefs.touch(name);
        self.persist_scheme_prefs();
        self.dirty += 1;
        cx.notify();
    }

    /// 切换收藏标记。纯 UI 状态，不触发 dirty，也不写 orca-config.lua。
    fn toggle_scheme_favorite(&mut self, name: &str, cx: &mut Context<Self>) {
        self.scheme_prefs.toggle_favorite(name);
        self.persist_scheme_prefs();
        cx.notify();
    }

    /// 保存偏好到 exe 同目录；失败时静默忽略（UI 状态不应阻断配置编辑）。
    fn persist_scheme_prefs(&self) {
        if let Some(path) = default_state_path() {
            let _ = self.scheme_prefs.save(&path);
        }
    }

    fn render_color_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let q = self.scheme_filter.clone();
        let searching = !q.is_empty();
        let selected = self.form.color_scheme.clone();
        let prefs = self.scheme_prefs.clone();
        let show_all = self.show_all_schemes;
        let curated_count = self.schemes.len();
        let all_count = self.all_schemes.len();
        // 默认浏览全部内置方案（恢复旧版「打开就很多」的体验）；
        // 搜索始终覆盖全部方案，不受当前筛选影响。
        let mut list: Vec<SchemeInfo> = if searching || show_all {
            self.all_schemes
                .iter()
                .filter(|s| {
                    q.is_empty()
                        || s.name.to_lowercase().contains(&q)
                        || s.display_name.to_lowercase().contains(&q)
                })
                .cloned()
                .collect()
        } else {
            self.schemes.clone()
        };
        // 当前方案若不在当前列表（例如在「精选」视图里选了一个非精选方案），
        // 补一张置顶，避免选中项凭空消失。
        if !show_all && !searching && !selected.is_empty() && !list.iter().any(|s| s.name == selected) {
            if let Some(cur) = self.all_schemes.iter().find(|s| s.name == selected) {
                list.insert(0, cur.clone());
            }
        }
        // 排序：收藏置顶 → 最近使用 → 其余按目录顺序。
        list.sort_by_key(|s| prefs.rank(&s.name));
        let visible_count = list.len();
        let grid = div()
            .flex().flex_wrap().gap_3().content_start()
            .h(px(420.)).id("scheme-grid").overflow_y_scroll()
            .p_3().rounded(px(18.))
            .bg(theme::bg_soft())
            .border_1().border_color(theme::border())
            .children(list.into_iter().map(|sc| {
                let entity_select = cx.entity();
                let entity_star = cx.entity();
                let name = sc.name.clone();
                let name_star = name.clone();
                let is_selected = selected == sc.name;
                let is_fav = prefs.is_favorite(&sc.name);
                let fg = hex_rgb(&sc.foreground);
                div().relative().w(px(196.)).p_3().rounded(px(14.))
                    .bg(hex_rgb(&sc.background))
                    .shadow_md()
                    .when(is_selected, |d| {
                        d.border_2()
                            .border_color(theme::accent())
                            .shadow_lg()
                    })
                    .when(!is_selected, |d| d.border_1().border_color(rgba(0x48444B33)))
                    // 只有内容区负责选中；星标是兄弟节点，点它不会冒泡到内容区。
                    .child(
                        div().cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                                let name = name.clone();
                                entity_select.update(app, |state: &mut ConfigUi, cx| state.select_scheme(&name, cx));
                            })
                            .child(
                                div().pr_5().text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(fg).text_ellipsis().child(sc.display_name.clone()),
                            )
                            .child(
                                div().mt_1().text_size(px(16.)).text_color(fg)
                                    .child("Aa 文字"),
                            )
                            .when(!sc.note.is_empty(), |d| d.child(
                                div().mt_1().text_size(px(10.)).text_color(fg).child(sc.note.clone()),
                            ))
                            .child(
                                div().mt_1().text_size(px(9.)).text_color(fg)
                                    .text_ellipsis().child(sc.name.clone()),
                            )
                            .child(
                                div().flex().flex_wrap().gap(px(2.)).mt_1().children(
                                    sc.ansi.iter().chain(sc.brights.iter()).map(|c| {
                                        div().w(px(7.)).h(px(7.)).rounded_sm().bg(hex_rgb(c))
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div().absolute().top(px(7.)).right(px(7.)).w(px(22.)).h(px(22.))
                            .flex().items_center().justify_center().rounded_full().cursor_pointer()
                            .bg(theme::bg_base())
                            .text_size(px(12.))
                            .text_color(if is_fav { theme::accent() } else { theme::fg_on_dark_dim() })
                            .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                                let name = name_star.clone();
                                entity_star.update(app, |state: &mut ConfigUi, cx| state.toggle_scheme_favorite(&name, cx));
                            })
                            .child(if is_fav { "★" } else { "☆" }.to_string()),
                    )
            }));
        div().flex().flex_col().gap_3()
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(120.)).text_size(px(13.)).text_color(theme::fg_main()).child("配色方案"))
                    .child(self.input(&self.color_scheme_input)),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(120.)).text_size(px(13.)).text_color(theme::fg_main()).child("搜索"))
                    .child(self.input(&self.scheme_search)),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(
                        segment("scheme-scope-all", &format!("全部方案 {all_count}"), show_all)
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                this.show_all_schemes = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        segment("scheme-scope-curated", &format!("精选 {curated_count}"), !show_all)
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                this.show_all_schemes = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        div().text_size(px(11.)).text_color(theme::fg_dim())
                            .child(format!("当前显示 {visible_count} 个 / 共 {all_count} 个")),
                    ),
            )
            .child(
                div().text_size(px(11.)).text_color(theme::fg_dim())
                    .child("点 ★ 收藏；收藏置顶，其次按最近使用排序。「全部方案」包含所有内置方案，「精选」只保留代表方案；搜索始终覆盖全部方案与旧配置名。"),
            )
            .child(grid)
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(120.)).text_size(px(13.)).text_color(theme::fg_main()).child("前景色"))
                    .child(self.input(&self.foreground_input)),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(120.)).text_size(px(13.)).text_color(theme::fg_main()).child("背景色"))
                    .child(self.input(&self.background_input)),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(120.)).text_size(px(13.)).text_color(theme::fg_main()).child("光标色"))
                    .child(self.input(&self.cursor_color_input)),
            )
            .child(self.render_setting_rows(1, cx))
    }

    fn render_window_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let opacity_idx = settings::index("window_background_opacity").unwrap();
        div().flex().flex_col().gap_3()
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(180.)).text_size(px(13.)).text_color(theme::fg_main()).child("不透明度"))
                    .child(
                        div().flex_1()
                            .child(widgets::slider("opacity", self.form.scalars.float_at(opacity_idx) as f32, OPACITY_MIN, OPACITY_MAX, self.opacity_bounds.clone()))
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, w, cx| this.slider_down(SliderDrag::Opacity, e, w, cx)))
                            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| this.slider_move(SliderDrag::Opacity, e, w, cx)))
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::slider_up)),
                    )
                    .child(slider_value_box(format!("{:.0}%", self.form.scalars.float_at(opacity_idx) * 100.0))),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(180.)).text_size(px(13.)).text_color(theme::fg_main()).child("内边距 左"))
                    .child(div().flex_1().child(self.input(&self.padding_left_input)))
                    .child(slider_spacer()),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(180.)).text_size(px(13.)).text_color(theme::fg_main()).child("内边距 右"))
                    .child(div().flex_1().child(self.input(&self.padding_right_input)))
                    .child(slider_spacer()),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(180.)).text_size(px(13.)).text_color(theme::fg_main()).child("内边距 上"))
                    .child(div().flex_1().child(self.input(&self.padding_top_input)))
                    .child(slider_spacer()),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(180.)).text_size(px(13.)).text_color(theme::fg_main()).child("内边距 下"))
                    .child(div().flex_1().child(self.input(&self.padding_bottom_input)))
                    .child(slider_spacer()),
            )
            .child(self.render_setting_rows(2, cx))
    }

    fn render_startup_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().gap_3()
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(180.)).text_size(px(13.)).text_color(theme::fg_main()).child("默认程序"))
                    .child(self.input(&self.default_prog_input))
                    .child(btn("浏览…", cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.pick_default_prog_file(window, cx)
                    })))
                    .child(div().text_size(px(11.)).text_color(theme::fg_dim())
                        .child("可执行文件路径；留空跟随默认（自动探测 pwsh 7 / powershell）")),
            )
            .child(self.render_setting_rows(4, cx))
    }

    /// 「关于」页：展示主程序版本标识。主界面标签栏右端不再显示版本号，
    /// 统一收拢到本页；格式与原标签栏常驻文本一致（Ver主.次 build<日期.序号>）。
    /// 版本值由 config-ui/build.rs 编译期注入（ORCA_GUI_VERSION 取自
    /// wezterm-gui/Cargo.toml，ORCA_BUILD_ID 取自 ../build-id.txt）。
    fn render_about_tab(&mut self, _cx: &mut Context<Self>) -> impl IntoElement {
        let pkg_ver = env!("ORCA_GUI_VERSION");
        let pkg_ver = &pkg_ver[..pkg_ver.rfind('.').unwrap_or(pkg_ver.len())];
        div().flex().flex_col().gap_4().py_1()
            .child(
                div().flex().items_end().gap_3()
                    .child(
                        div()
                            .font_family("Georgia")
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_size(px(38.))
                            .text_color(theme::fg_main())
                            .child("orca-term"),
                    )
                    .child(
                        div()
                            .mb_1()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .bg(theme::accent())
                            .text_color(theme::velvet_ink())
                            .font_family("Georgia")
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_size(px(11.))
                            .child("ORCA SILK"),
                    ),
            )
            .child(
                div().text_size(px(14.)).text_color(theme::fg_dim())
                    .child(format!("Ver{pkg_ver} build{}", env!("ORCA_BUILD_ID"))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p(px(18.))
                    .rounded(px(18.))
                    .bg(theme::bg_soft())
                    .border_1()
                    .border_color(theme::border())
                    .child(
                        div()
                            .font_family("Georgia")
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_size(px(13.))
                            .text_color(theme::fg_main())
                            .child("ORCA PALETTE"),
                    )
                    .child(
                        div().text_size(px(11.)).text_color(theme::fg_dim())
                            .child("以参考色卡的五种颜色统一配置界面：奶油纸面承载内容，水青负责选中与主操作，蓝色负责层次与焦点，朱砂只用于提醒，丝绒墨收束文字与边框。"),
                    )
                    .child(palette_cards()),
            )
            .child(
                div().text_size(px(11.)).text_color(theme::fg_dim())
                    .child("基于 WezTerm (MIT)"),
            )
    }
}

/// 键位编辑可用的动作清单:(变体名, 预绑定参数, 界面标签)。
/// 参数在清单里预绑定并拆成独立动作（复制到剪贴板/主选区、上一个/下一个标签页…），
/// 界面不设参数输入框——用户流程固定为「选动作 → 录按键 → 添加」。
/// 不在清单里的复杂动作（CloseCurrentTab/SplitPane 等）暂不支持；需要时扩充此表
///（产品决策：配置文件由界面全量管理，不提供手写 Lua 入口）。
const EDITABLE_ACTIONS: &[(&str, &str, &str)] = &[
    ("CopyTo", "Clipboard", "复制到剪贴板"),
    ("CopyTo", "PrimarySelection", "复制到主选区"),
    ("PasteFrom", "Clipboard", "从剪贴板粘贴"),
    ("PasteFrom", "PrimarySelection", "从主选区粘贴"),
    ("SpawnTab", "", "新建标签页"),
    ("SpawnWindow", "", "新建窗口"),
    ("SplitHorizontal", "", "水平分割"),
    ("SplitVertical", "", "垂直分割"),
    ("ReloadConfiguration", "", "重载配置"),
    ("ToggleFullScreen", "", "切换全屏"),
    ("TogglePaneZoomState", "", "切换面板缩放"),
    ("ActivateCopyMode", "", "激活复制模式"),
    ("QuickSelect", "", "快速选择"),
    ("ShowLauncher", "", "显示启动器"),
    ("ResetFontSize", "", "重置字体大小"),
    ("IncreaseFontSize", "", "增大字体"),
    ("DecreaseFontSize", "", "减小字体"),
    ("ScrollToTop", "", "滚动到顶部"),
    ("ScrollToBottom", "", "滚动到底部"),
    ("ActivateTabRelative", "-1", "上一个标签页"),
    ("ActivateTabRelative", "1", "下一个标签页"),
    ("MoveTabRelative", "-1", "左移标签页"),
    ("MoveTabRelative", "1", "右移标签页"),
];

fn bindings_equal(a: &[Binding], b: &[Binding]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b.iter()).all(|(x, y)| {
            x.combo() == y.combo()
                && x.action_name == y.action_name
                && x.action_arg == y.action_arg
        })
}

fn key_display(k: &str) -> String {
    match k {
        "left" => "LeftArrow",
        "right" => "RightArrow",
        "up" => "UpArrow",
        "down" => "DownArrow",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "enter" | "return" => "Enter",
        "escape" => "Escape",
        "space" => "Space",
        "tab" => "Tab",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "insert" => "Insert",
        "home" => "Home",
        "end" => "End",
        other => other,
    }
    .to_string()
}

fn keystroke_to_wezterm(e: &KeyDownEvent) -> (String, String) {
    let m = &e.keystroke.modifiers;
    let mut parts = vec![];
    if m.control {
        parts.push("CTRL");
    }
    if m.platform {
        parts.push("SUPER");
    }
    if m.alt {
        parts.push("ALT");
    }
    if m.shift {
        parts.push("SHIFT");
    }
    (parts.join("|"), key_display(&e.keystroke.key))
}

fn action_display(b: &Binding) -> String {
    if b.is_disable() {
        return "禁用默认键位".to_string();
    }
    match EDITABLE_ACTIONS
        .iter()
        .find(|(n, a, _)| *n == b.action_name && *a == b.action_arg)
    {
        Some((_, _, label)) => label.to_string(),
        None => {
            let name_cn = default_binding_action_cn(&b.action_name);
            if b.action_arg.is_empty() {
                name_cn
            } else {
                format!("{} {}", name_cn, b.action_arg)
            }
        }
    }
}

/// 键位列表行：自定义绑定 / 默认键位 / 分区标题 / 空列表提示。
/// uniform_list 要求统一行高，标题与提示也作为普通行混入同一张表。
#[derive(Clone, Copy)]
enum KeyRowKind {
    Custom(usize),
    Default(usize),
    Divider,
    EmptyHint,
}

/// 「删除绑定」按钮的目标语义：
/// - Custom(i)：删除用户自定义条目（禁用占位条目也走这里，删它=恢复默认）
/// - DefaultDisable(j)：选中的默认键仍生效 → 写入禁用占位
/// - DefaultRestore(j)：选中的默认键已被禁用 → 移除禁用占位
#[derive(Clone, Copy)]
enum DeleteTarget {
    Custom(usize),
    DefaultDisable(usize),
    DefaultRestore(usize),
}

fn binding_row_matches(mods: &str, key: &str, act: &str, q: &str) -> bool {
    q.is_empty()
        || mods.to_lowercase().contains(q)
        || key.to_lowercase().contains(q)
        || act.to_lowercase().contains(q)
}

/// 按搜索词构建键位列表行序列：自定义绑定 → 分隔线 →（空提示）→ 默认键位。
fn build_key_rows(bindings: &[Binding], q: &str) -> Vec<KeyRowKind> {
    let mut rows = Vec::new();
    for (i, b) in bindings.iter().enumerate() {
        if binding_row_matches(&b.mods, &b.key, &action_display(b), q) {
            rows.push(KeyRowKind::Custom(i));
        }
    }
    rows.push(KeyRowKind::Divider);
    if bindings.is_empty() {
        rows.push(KeyRowKind::EmptyHint);
    }
    for (j, (dm, dk, dact)) in keybinds::DEFAULT_BINDINGS.iter().enumerate() {
        if binding_row_matches(dm, dk, &default_binding_action_cn(dact), q) {
            rows.push(KeyRowKind::Default(j));
        }
    }
    rows
}

impl ConfigUi {
    /// 当前编辑器「目标动作」：优先取 custom_action（清单外的遗留动作），
    /// 否则取 EDITABLE_ACTIONS 中被选中的下标；都没有返回 None。
    fn action_for_editor(&self) -> Option<(String, String)> {
        if let Some((n, a)) = self.custom_action.as_ref() {
            return Some((n.clone(), a.clone()));
        }
        self.edit_action.map(|idx| {
            let (n, a, _) = EDITABLE_ACTIONS[idx];
            (n.to_string(), a.to_string())
        })
    }

    /// 在 self.bindings 中找与给定动作 (name+arg) 匹配的那一行下标。
    /// 「同动作」只看动作名+参数，按键组合不同不算——避免误覆盖兄弟绑定。
    fn binding_index_for(&self, name: &str, arg: &str) -> Option<usize> {
        self.bindings
            .iter()
            .position(|b| b.action_name == name && b.action_arg == arg)
    }

    /// 默认表某行的组合键是否已被用户的禁用占位条目禁用。
    fn combo_is_disabled(&self, mods: &str, key: &str) -> bool {
        let target = (keybinds::norm_mods(mods), key.to_lowercase());
        self.bindings
            .iter()
            .any(|b| b.is_disable() && b.combo() == target)
    }

    /// 计算某动作当前生效的组合键基线（编辑器预填值）：自定义条目优先，
    /// 否则取仍生效的默认键；两者皆无 → None（未绑定）。
    /// 保存时自动提交键位草案用它判断「用户是否真的改了键」——
    /// 与基线相同则跳过，避免无谓 upsert / 误触发恢复默认分支。
    fn keybind_baseline_combo(&self, name: &str, arg: &str) -> Option<(String, String)> {
        if let Some(i) = self.binding_index_for(name, arg) {
            if i < self.bindings.len() {
                let b = &self.bindings[i];
                return Some((keybinds::norm_mods(&b.mods), b.key.to_lowercase()));
            }
        }
        if let Some((_, dm, dk)) = keybinds::default_binding_for_action(name, arg) {
            if !self.combo_is_disabled(&dm, &dk) {
                return Some((keybinds::norm_mods(&dm), dk.to_lowercase()));
            }
        }
        None
    }

    /// 按动作 (name,arg) 落定第一步选择：清单内→高亮标签；清单外→暂存原样。
    fn set_action_target_from(&mut self, name: &str, arg: &str) {
        match EDITABLE_ACTIONS.iter().position(|(n, a, _)| *n == name && *a == arg) {
            Some(idx) => {
                self.edit_action = Some(idx);
                self.custom_action = None;
            }
            None => {
                self.edit_action = None;
                self.custom_action = Some((name.to_string(), arg.to_string()));
            }
        }
    }

    fn clear_edit_inputs(&mut self, cx: &mut Context<Self>) {
        self.set_input(&self.edit_mods_input, "", cx);
        self.set_input(&self.edit_key_input, "", cx);
    }

    /// 选中动作后的统一落点：自定义绑定优先高亮；否则查**仍生效**的默认键
    /// → 高亮默认行并回填组合键；默认键已禁用或该动作无默认键 → 视为未绑定。
    fn focus_action(&mut self, name: &str, arg: &str, cx: &mut Context<Self>) {
        self.selected_binding = None;
        self.selected_default = None;
        match self.binding_index_for(name, arg) {
            Some(i) => {
                self.selected_binding = Some(i);
                let b = self.bindings[i].clone();
                self.set_input(&self.edit_mods_input, &b.mods, cx);
                self.set_input(&self.edit_key_input, &b.key, cx);
            }
            None => match keybinds::default_binding_for_action(name, arg) {
                Some((j, dm, dk)) if !self.combo_is_disabled(&dm, &dk) => {
                    self.selected_default = Some(j);
                    self.set_input(&self.edit_mods_input, &dm, cx);
                    self.set_input(&self.edit_key_input, &dk, cx);
                }
                _ => self.clear_edit_inputs(cx),
            },
        }
        self.set_input_disabled(&self.edit_mods_input, false, cx);
        self.set_input_disabled(&self.edit_key_input, false, cx);
        self.scroll_to_selection();
        cx.notify();
    }

    /// 把当前高亮行滚进列表视口（已完全可见时不滚动）。
    fn scroll_to_selection(&self) {
        let rows = build_key_rows(&self.bindings, &self.key_filter);
        let target = if let Some(i) = self.selected_binding {
            rows.iter().position(|r| matches!(r, KeyRowKind::Custom(x) if *x == i))
        } else {
            self.selected_default
                .and_then(|j| rows.iter().position(|r| matches!(r, KeyRowKind::Default(x) if *x == j)))
        };
        if let Some(pos) = target {
            self.keys_list_scroll.scroll_to_item(pos, ScrollStrategy::Center);
        }
    }

    /// 「删除绑定」按钮的当前目标；None 时按钮不渲染。
    fn delete_target(&self) -> Option<DeleteTarget> {
        if let Some(i) = self.selected_binding {
            if i < self.bindings.len() {
                let b = &self.bindings[i];
                // 禁用占位条目不对应编辑器动作，选中它只为删除（=恢复默认）
                if b.is_disable() {
                    return Some(DeleteTarget::Custom(i));
                }
                if let Some((name, arg)) = self.action_for_editor() {
                    if b.action_name == name && b.action_arg == arg {
                        return Some(DeleteTarget::Custom(i));
                    }
                }
            }
        }
        if let Some(j) = self.selected_default {
            let (dm, dk, _) = keybinds::DEFAULT_BINDINGS[j];
            return if self.combo_is_disabled(dm, dk) {
                Some(DeleteTarget::DefaultRestore(j))
            } else {
                Some(DeleteTarget::DefaultDisable(j))
            };
        }
        None
    }

    fn select_action_tag(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.edit_action = Some(idx);
        self.custom_action = None;
        let (name, arg) = {
            let (n, a, _) = EDITABLE_ACTIONS[idx];
            (n.to_string(), a.to_string())
        };
        self.focus_action(&name, &arg, cx);
    }

    fn select_binding(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.bindings.len() {
            return;
        }
        self.selected_binding = Some(i);
        self.selected_default = None;
        let b = self.bindings[i].clone();
        self.set_input(&self.edit_mods_input, &b.mods, cx);
        self.set_input(&self.edit_key_input, &b.key, cx);
        // 选中行同样落定了编辑目标动作 → 录入框解禁
        self.set_input_disabled(&self.edit_mods_input, false, cx);
        self.set_input_disabled(&self.edit_key_input, false, cx);
        // 禁用占位条目不代表任何可编辑动作：保持当前动作选择不变，
        // 选中它只为删除（恢复默认）。
        if !b.is_disable() {
            self.set_action_target_from(&b.action_name, &b.action_arg);
        }
        cx.notify();
    }

    /// 点选默认键位行：落定其动作（清单外的也支持）、回填组合键、解禁录入区。
    /// 已禁用的行同样可点——那是「恢复默认」的入口。
    fn select_default(&mut self, j: usize, cx: &mut Context<Self>) {
        let Some((name, arg)) = keybinds::default_action_at(j) else {
            return;
        };
        let (dm, dk) = {
            let (dm, dk, _) = keybinds::DEFAULT_BINDINGS[j];
            (dm.to_string(), dk.to_string())
        };
        self.selected_default = Some(j);
        self.selected_binding = None;
        self.set_input(&self.edit_mods_input, &dm, cx);
        self.set_input(&self.edit_key_input, &dk, cx);
        self.set_input_disabled(&self.edit_mods_input, false, cx);
        self.set_input_disabled(&self.edit_key_input, false, cx);
        self.set_action_target_from(&name, &arg);
        cx.notify();
    }

    /// 「应用绑定」：按动作 (name+arg) upsert 用户自定义条目（有则覆盖、无则追加）。
    /// 对带内置默认键的动作额外执行「覆盖」语义（用户选定：改绑即换键）：
    /// · 录成别的组合键 → 自动给旧默认键补一条禁用占位；
    /// · 录回默认组合键 → 移除该动作的自定义条目与禁用占位 = 恢复默认。
    /// 所有字段先规范化校验，失败在顶部错误横幅给出一句话原因——绝不静默无效。
    fn apply_binding(&mut self, cx: &mut Context<Self>) {
        let read = |e: &Option<Entity<TextInput>>| {
            e.as_ref().map(|e| e.read(cx).content.to_string()).unwrap_or_default()
        };
        let fail = |this: &mut Self, msg: String, cx: &mut Context<Self>| {
            this.error = Some(format!("键位编辑：{msg}"));
            cx.notify();
        };
        let (name, arg) = if let Some((n, a)) = self.custom_action.clone() {
            (n, a)
        } else if let Some(idx) = self.edit_action {
            let (n, a, _) = EDITABLE_ACTIONS[idx];
            (n.to_string(), a.to_string())
        } else {
            return fail(self, "请先在第一步选择动作".into(), cx);
        };
        let mods = match normalize_mods(&read(&self.edit_mods_input)) {
            Ok(m) => m,
            Err(token) => {
                return fail(self, format!("无法识别的修饰键「{token}」（可用 CTRL/SHIFT/ALT/SUPER，分隔符用 + 或 |，或点「录入按键」）"), cx);
            }
        };
        let key = match normalize_key(&read(&self.edit_key_input)) {
            Ok(k) => k,
            Err(msg) => return fail(self, msg, cx),
        };

        if let Some((row, dm, dk)) = keybinds::default_binding_for_action(&name, &arg) {
            let def_combo = (keybinds::norm_mods(&dm), dk.to_lowercase());
            if (keybinds::norm_mods(&mods), key.to_lowercase()) == def_combo {
                // 录回默认键：清掉该动作的自定义条目与默认键禁用占位 = 恢复出厂行为
                self.bindings.retain(|b| {
                    !(b.action_name == name && b.action_arg == arg)
                        && !(b.is_disable() && b.combo() == def_combo)
                });
                self.selected_binding = None;
                self.selected_default = Some(row);
                self.dirty += 1;
                self.error = None;
                self.scroll_to_selection();
                cx.notify();
                return;
            }
            // 改绑成新组合键：upsert 动作条目；旧默认键仍生效才补禁用占位
            self.upsert_binding(Binding { mods, key, action_name: name, action_arg: arg });
            if !self.combo_is_disabled(&dm, &dk) {
                self.bindings.push(Binding {
                    mods: dm,
                    key: dk,
                    action_name: keybinds::DISABLE_DEFAULT_ASSIGNMENT.into(),
                    action_arg: String::new(),
                });
            }
        } else {
            // 无默认键的动作：纯 upsert
            self.upsert_binding(Binding { mods, key, action_name: name, action_arg: arg });
        }
        self.dirty += 1;
        self.error = None;
        self.scroll_to_selection();
        cx.notify();
    }

    /// 同动作 (name+arg) 条目覆盖或追加，并把选中态指向该行。
    fn upsert_binding(&mut self, b: Binding) {
        match self.binding_index_for(&b.action_name, &b.action_arg) {
            Some(i) => {
                self.bindings[i] = b;
                self.selected_binding = Some(i);
            }
            None => {
                self.bindings.push(b);
                self.selected_binding = Some(self.bindings.len() - 1);
            }
        }
        self.selected_default = None;
    }

    /// 「删除绑定 / 恢复默认」按钮入口，目标语义由 delete_target() 决定：
    /// 删自定义条目后清空录入框但保留动作选择（可立刻录新键再应用）；
    /// 禁用/恢复默认键后保持默认行选中，按钮文案随之切换，可反复反悔。
    fn delete_binding(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.delete_target() else {
            return;
        };
        match target {
            DeleteTarget::Custom(i) => {
                self.bindings.remove(i);
                self.selected_binding = None;
                self.clear_edit_inputs(cx);
            }
            DeleteTarget::DefaultDisable(j) => {
                let (dm, dk, _) = keybinds::DEFAULT_BINDINGS[j];
                self.bindings.push(Binding {
                    mods: dm.to_string(),
                    key: dk.to_string(),
                    action_name: keybinds::DISABLE_DEFAULT_ASSIGNMENT.into(),
                    action_arg: String::new(),
                });
                // selected_default 保持 Some(j)：按钮随即变为「恢复默认」
                // 清空录入框：残留的默认组合键会被保存时自动提交误判为「录回默认键」，
                // 从而撤销刚做的禁用——清空后空输入=合法禁用态，跳过自动提交。
                self.clear_edit_inputs(cx);
            }
            DeleteTarget::DefaultRestore(j) => {
                let (dm, dk, _) = keybinds::DEFAULT_BINDINGS[j];
                let def_combo = (keybinds::norm_mods(dm), dk.to_lowercase());
                self.bindings
                    .retain(|b| !(b.is_disable() && b.combo() == def_combo));
                // selected_default 保持 Some(j)：按钮变回「删除绑定」
            }
        }
        self.dirty += 1;
        cx.notify();
    }

    /// 从编辑器输入框收集一条连接草案：名称留空自动命名，端口解析失败回退 22。
    /// 输入框只是暂存区，是否入列由调用方决定（添加=新条目，应用=写回选中）。
    fn ssh_conn_from_editor(&self, cx: &App) -> SshConnection {
        let text = |slot: &Option<Entity<TextInput>>| {
            slot.as_ref()
                .map(|e| e.read(cx).content.trim().to_string())
                .unwrap_or_default()
        };
        let name = text(&self.ssh_name_input);
        let name = if name.is_empty() {
            format!("连接{}", self.ssh_conns.len() + 1)
        } else {
            name
        };
        SshConnection {
            name,
            host: text(&self.ssh_host_input),
            port: text(&self.ssh_port_input).parse::<u16>().unwrap_or(22),
            username: text(&self.ssh_user_input),
            key_path: text(&self.ssh_key_input),
            initial_command: text(&self.ssh_cmd_input),
            sftp_command: text(&self.ssh_sftp_input),
        }
    }

    fn select_ssh(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.ssh_conns.len() {
            return;
        }
        self.selected_ssh = Some(i);
        let c = self.ssh_conns[i].clone();
        self.set_input(&self.ssh_name_input, &c.name, cx);
        self.set_input(&self.ssh_host_input, &c.host, cx);
        self.set_input(&self.ssh_port_input, &c.port.to_string(), cx);
        self.set_input(&self.ssh_user_input, &c.username, cx);
        self.set_input(&self.ssh_key_input, &c.key_path, cx);
        self.set_input(&self.ssh_cmd_input, &c.initial_command, cx);
        self.set_input(&self.ssh_sftp_input, &c.sftp_command, cx);
        cx.notify();
    }

    fn add_ssh(&mut self, cx: &mut Context<Self>) {
        // 先填后加：编辑器内容作为草案，点「添加连接」才入列为新连接
        let conn = self.ssh_conn_from_editor(cx);
        self.ssh_conns.push(conn);
        let i = self.ssh_conns.len() - 1;
        self.dirty += 1;
        self.select_ssh(i, cx);
    }

    /// 编辑器草案写回选中的连接（「应用修改」按钮）。
    fn apply_ssh(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.selected_ssh else { return };
        if i >= self.ssh_conns.len() {
            return;
        }
        self.ssh_conns[i] = self.ssh_conn_from_editor(cx);
        self.dirty += 1;
        self.select_ssh(i, cx);
    }

    /// 上移/下移连接（delta = -1 / +1）：与相邻项交换，选中项跟随移动。
    /// 保存时 ssh_domains 与 launch_menu 都按此顺序重写，终端右键「+」
    /// 启动菜单里的 SSH 连接顺序随之变化。
    fn move_ssh(&mut self, i: usize, delta: isize, cx: &mut Context<Self>) {
        let len = self.ssh_conns.len();
        if i >= len {
            return;
        }
        let to = match delta {
            -1 => match i.checked_sub(1) {
                Some(prev) => prev,
                None => return,
            },
            1 => (i + 1).min(len - 1),
            _ => return,
        };
        if to == i {
            return;
        }
        let conn = self.ssh_conns.remove(i);
        self.ssh_conns.insert(to, conn);
        // 选中索引随条目一起移动；其余条目按删除/插入的方向整体偏移一格。
        self.selected_ssh = match self.selected_ssh {
            Some(sel) if sel == i => Some(to),
            Some(sel) if i < sel && sel <= to => Some(sel - 1),
            Some(sel) if to <= sel && sel < i => Some(sel + 1),
            other => other,
        };
        self.dirty += 1;
        cx.notify();
    }

    /// 清空编辑器并取消选中，回到「填写新连接」草案态。
    fn new_ssh(&mut self, cx: &mut Context<Self>) {
        self.selected_ssh = None;
        for e in [
            &self.ssh_name_input,
            &self.ssh_host_input,
            &self.ssh_user_input,
            &self.ssh_key_input,
            &self.ssh_cmd_input,
            &self.ssh_sftp_input,
        ] {
            self.set_input(e, "", cx);
        }
        self.set_input(&self.ssh_port_input, "22", cx);
        cx.notify();
    }

    // ===== 标签栏页「发送指令列表」（U+E6E4 弹层菜单条目）=====

    /// 从草案输入框收集一条指令；command 为空视为无效（发送空串无意义），
    /// 输入框只是暂存区，是否入列由调用方决定（添加=新条目，应用=写回选中）。
    fn tab_cmd_from_editor(&self, cx: &App) -> Option<TabButtonCommand> {
        let text = |slot: &Option<Entity<TextInput>>| {
            slot.as_ref()
                .map(|e| e.read(cx).content.trim().to_string())
                .unwrap_or_default()
        };
        let command = text(&self.tab_cmd_command_input);
        if command.is_empty() {
            return None;
        }
        Some(TabButtonCommand {
            label: text(&self.tab_cmd_label_input),
            command,
        })
    }

    fn select_tab_cmd(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.tab_cmds.len() {
            return;
        }
        self.selected_tab_cmd = Some(i);
        let c = self.tab_cmds[i].clone();
        self.set_input(&self.tab_cmd_label_input, &c.label, cx);
        self.set_input(&self.tab_cmd_command_input, &c.command, cx);
        cx.notify();
    }

    fn add_tab_cmd(&mut self, cx: &mut Context<Self>) {
        // 先填后加：编辑器内容作为草案，点「添加指令」才入列
        let Some(cmd) = self.tab_cmd_from_editor(cx) else {
            self.error = Some("指令内容不能为空：请在「指令」框填写要发送的命令".into());
            cx.notify();
            return;
        };
        self.tab_cmds.push(cmd);
        let i = self.tab_cmds.len() - 1;
        self.dirty += 1;
        self.select_tab_cmd(i, cx);
    }

    /// 编辑器草案写回选中的条目（「应用修改」按钮）。
    fn apply_tab_cmd(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.selected_tab_cmd else { return };
        if i >= self.tab_cmds.len() {
            return;
        }
        let Some(cmd) = self.tab_cmd_from_editor(cx) else {
            self.error = Some("指令内容不能为空：请在「指令」框填写要发送的命令".into());
            cx.notify();
            return;
        };
        self.tab_cmds[i] = cmd;
        self.dirty += 1;
        self.select_tab_cmd(i, cx);
    }

    /// 清空编辑器并取消选中，回到「填写新指令」草案态。
    fn new_tab_cmd(&mut self, cx: &mut Context<Self>) {
        self.selected_tab_cmd = None;
        self.set_input(&self.tab_cmd_label_input, "", cx);
        self.set_input(&self.tab_cmd_command_input, "", cx);
        cx.notify();
    }

    fn delete_tab_cmd(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.selected_tab_cmd.take() {
            if i < self.tab_cmds.len() {
                self.tab_cmds.remove(i);
                self.dirty += 1;
                self.set_input(&self.tab_cmd_label_input, "", cx);
                self.set_input(&self.tab_cmd_command_input, "", cx);
                cx.notify();
            }
        }
    }

    /// 标签栏页：顶部「发送指令列表」编辑器（U+E6E4 弹层菜单条目，草案
    /// 模式与 SSH 连接页一致）+ 下方注册表标量行。
    fn render_tabbar_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let cmds = self.tab_cmds.clone();
        let selected = self.selected_tab_cmd;

        let mut list = div().flex().flex_col().gap_1();
        for (i, c) in cmds.iter().enumerate() {
            let is_sel = selected == Some(i);
            let entity = cx.entity();
            let has_label = !c.label.trim().is_empty();
            let mut row = div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py(px(7.))
                .rounded(px(10.))
                .cursor_pointer()
                .when(is_sel, |d| d.bg(theme::selected_row()).text_color(theme::fg_main()))
                .when(!is_sel, |d| {
                    d.bg(theme::bg_elevated())
                        .hover(|s| s.bg(theme::bg_soft()))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                        entity.update(app, |state: &mut ConfigUi, cx| state.select_tab_cmd(i, cx));
                    },
                );

            if has_label {
                row = row
                    .child(
                        div()
                            .w(px(110.))
                            .text_size(px(12.))
                            .font_family("JetBrains Mono")
                            .text_color(theme::fg_main())
                            .child(c.label.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.))
                            .text_color(theme::fg_dim())
                            .child(c.command.clone()),
                    );
            } else {
                row = row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .font_family("JetBrains Mono")
                        .text_color(theme::fg_main())
                        .child(c.command.clone()),
                );
            }
            list = list.child(row);
        }
        if cmds.is_empty() {
            list = list.child(
                div().text_size(px(11.)).text_color(theme::fg_dim())
                    .child("尚无指令，在右侧填写后点「添加指令」。列表为空时点主界面 e6e4 按钮会直接打开本设置窗体"),
            );
        }

        let has_sel = selected.is_some();
        let editor = div().flex_1().min_w_0().flex().flex_col().gap_2()
            .p_3().rounded(px(18.)).bg(theme::bg_elevated())
            .border_1().border_color(theme::border())
            .child(
                div().flex().items_center().gap_2()
                    .child(lbl("显示名称"))
                    .child(self.input(&self.tab_cmd_label_input)),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(lbl("指令"))
                    .child(self.input(&self.tab_cmd_command_input)),
            )
            .child(
                div().flex().gap_2()
                    .child(btn("添加指令", cx.listener(|this, _: &MouseDownEvent, _, cx| this.add_tab_cmd(cx))))
                    .when(has_sel, |d| {
                        d.child(btn("新建", cx.listener(|this, _: &MouseDownEvent, _, cx| this.new_tab_cmd(cx))))
                            .child(btn("应用修改", cx.listener(|this, _: &MouseDownEvent, _, cx| this.apply_tab_cmd(cx))))
                            .child(btn("删除选中", cx.listener(|this, _: &MouseDownEvent, _, cx| this.delete_tab_cmd(cx))))
                    }),
            )
            .child(
                div().text_size(px(11.)).text_color(theme::fg_dim())
                    .child("点主界面标签栏右端的云命令行按钮（e6e4）弹出此列表：Enter 或左键点击条目即向当前终端发送该指令并回车执行；显示名称留空时列表显示指令本身；弹层内「/」可模糊过滤，Esc 取消。"),
            );

        div().flex().flex_col().gap_3()
            .child(
                div().flex().gap_3()
                    .child(
                        div().w(px(280.)).flex().flex_col().gap_1().p_3().rounded(px(18.)).bg(theme::bg_soft())
                            .border_1().border_color(theme::border())
                            .child(div().text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(theme::fg_main()).child("发送指令列表"))
                            .child(list),
                    )
                    .child(editor),
            )
            .child(self.render_setting_rows(3, cx))
    }

    /// 弹出系统文件选择框选 SSH 私钥文件，结果写回私钥路径输入框。
    /// gpui Windows 无现成文件对话框，直接调 Win32 comdlg32 GetOpenFileNameW
    /// （PowerShell 子进程方案会闪 conhost 终端窗体，已废弃）。
    /// 同步等待返回（对话框打开期间配置窗口不重绘，属可接受代价）。
    fn pick_private_key_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = pick_file_win32(window, "选择 SSH 私钥文件");
        if let (Some(path), Some(entity)) = (path, self.ssh_key_input.as_ref()) {
            entity.update(cx, |input, cx| input.set_content(&path, cx));
        }
    }

    /// 弹出系统文件选择框选默认启动程序（可执行文件），结果写回输入框。
    /// 触发输入框的 observe 联动（split 逗号参数 → form.default_prog），无需重复赋值。
    fn pick_default_prog_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = pick_file_win32(window, "选择默认启动程序");
        if let (Some(path), Some(entity)) = (path, self.default_prog_input.as_ref()) {
            entity.update(cx, |input, cx| input.set_content(&path, cx));
        }
    }

    /// 弹出系统文件选择框选 SFTP 工具程序（如 WinSCP.exe），结果写回输入框。
    fn pick_sftp_program_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = pick_file_win32(window, "选择 SFTP 工具程序");
        if let (Some(path), Some(entity)) = (path, self.ssh_sftp_input.as_ref()) {
            entity.update(cx, |input, cx| input.set_content(&path, cx));
        }
    }

    fn delete_ssh(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.selected_ssh.take() {
            if i < self.ssh_conns.len() {
                self.ssh_conns.remove(i);
                self.dirty += 1;
                for e in [
                    &self.ssh_name_input,
                    &self.ssh_host_input,
                    &self.ssh_user_input,
                    &self.ssh_key_input,
                    &self.ssh_cmd_input,
                    &self.ssh_sftp_input,
                ] {
                    self.set_input(e, "", cx);
                }
                self.set_input(&self.ssh_port_input, "22", cx);
                cx.notify();
            }
        }
    }

    /// 编辑器草案里私钥路径的状态：""=未填（不显示标识） "ok"=存在 "bad"=不存在
    fn ssh_editor_key_state(&self, cx: &App) -> &'static str {
        let Some(e) = &self.ssh_key_input else { return "" };
        let path = e.read(cx).content.trim();
        if path.is_empty() {
            return "";
        }
        if std::path::Path::new(path).is_file() {
            "ok"
        } else {
            "bad"
        }
    }

    fn render_ssh_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let conns = self.ssh_conns.clone();
        let selected = self.selected_ssh;

        let total = conns.len();
        let mut list = div().flex().flex_col().gap_1();
        for (i, c) in conns.iter().enumerate() {
            let is_sel = selected == Some(i);
            let entity = cx.entity();
            let entity_select = entity.clone();
            let entity_up = entity.clone();
            let entity_down = entity;
            let addr = if c.port == 22 {
                c.host.clone()
            } else {
                format!("{}:{}", c.host, c.port)
            };
            // 行背景与箭头在同一个 flex 行里；点击/选中只挂在左侧内容区，
            // 避免箭头点击冒泡到整行时用旧索引重新选中错误条目。
            list = list.child(
                div().flex().items_center().gap_1().px_3().py(px(7.)).rounded(px(10.))
                    .when(is_sel, |d| d.bg(theme::selected_row()))
                    .when(!is_sel, |d| d.bg(theme::bg_elevated()).hover(|s| s.bg(theme::bg_soft())))
                    .child(
                        div().flex_1().min_w_0().flex().items_center().gap_2().cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                                entity_select.update(app, |state: &mut ConfigUi, cx| state.select_ssh(i, cx));
                            })
                            .child(
                                div().w(px(110.)).text_size(px(12.)).font_family("JetBrains Mono")
                                    .text_color(theme::fg_main())
                                    .child(c.name.clone()),
                            )
                            .child(
                                div().min_w_0().text_size(px(12.)).text_color(theme::fg_dim()).child(addr),
                            ),
                    )
                    .child(arrow_btn("↑", i > 0, move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                        entity_up.update(app, |state: &mut ConfigUi, cx| state.move_ssh(i, -1, cx));
                    }))
                    .child(arrow_btn("↓", i + 1 < total, move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                        entity_down.update(app, |state: &mut ConfigUi, cx| state.move_ssh(i, 1, cx));
                    })),
            );
        }
        if conns.is_empty() {
            list = list.child(
                div().text_size(px(11.)).text_color(theme::fg_dim())
                    .child("尚无连接，在右侧填写后点「添加连接」"),
            );
        }

        let has_sel = selected.is_some();
        let key_state = self.ssh_editor_key_state(cx);
        let editor = div().flex_1().min_w_0().flex().flex_col().gap_2()
            .p_3().rounded(px(18.)).bg(theme::bg_elevated())
            .border_1().border_color(theme::border())
            .child(
                div().flex().items_center().gap_2()
                    .child(lbl("名称"))
                    .child(self.input(&self.ssh_name_input)),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(lbl("主机"))
                    .child(self.input(&self.ssh_host_input)),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(lbl("端口"))
                    .child(self.input(&self.ssh_port_input)),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(lbl("用户名"))
                    .child(self.input(&self.ssh_user_input)),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(lbl("私钥路径"))
                    .child(self.input(&self.ssh_key_input))
                    .child(btn("浏览…", cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.pick_private_key_file(window, cx)
                    })))
                    .when(!key_state.is_empty(), |d| {
                        d.child(
                            div().text_size(px(11.))
                                .text_color(if key_state == "ok" { theme::accent_text() } else { theme::danger() })
                                .child(if key_state == "ok" { "✓ 文件存在" } else { "✗ 文件不存在" }),
                        )
                    }),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(lbl("连接后命令"))
                    .child(self.input(&self.ssh_cmd_input)),
            )
            .child(
                div().flex().items_center().gap_2()
                    .child(lbl("SFTP 程序路径"))
                    .child(self.input(&self.ssh_sftp_input))
                    .child(btn("浏览…", cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.pick_sftp_program_file(window, cx)
                    }))),
            )
            .child(
                div().flex().gap_2()
                    .child(btn("添加连接", cx.listener(|this, _: &MouseDownEvent, _, cx| this.add_ssh(cx))))
                    .when(has_sel, |d| {
                        d.child(btn("新建", cx.listener(|this, _: &MouseDownEvent, _, cx| this.new_ssh(cx))))
                            .child(btn("应用修改", cx.listener(|this, _: &MouseDownEvent, _, cx| this.apply_ssh(cx))))
                            .child(btn("删除选中", cx.listener(|this, _: &MouseDownEvent, _, cx| this.delete_ssh(cx))))
                    }),
            )
            .child(
                div().text_size(px(11.)).text_color(theme::fg_dim())
                    .child("新增：先在上方填写各项，点「添加连接」才入列；修改：选中连接 → 改字段，保存时自动生效；「新建」清空编辑器重新填写。"),
            )
            .child(
                div().text_size(px(11.)).text_color(theme::fg_dim())
                    .child("排序：点每条连接右侧的 ↑ / ↓ 与相邻项交换；保存后终端右键「+」启动菜单里的 SSH 连接顺序同步更新。"),
            )
            .child(
                div().text_size(px(11.)).text_color(theme::fg_dim())
                    .child("认证顺序：私钥文件 → ssh-agent → 默认密钥；私钥路径留空即用 agent/默认密钥。保存后即可从终端连接。"),
            )
            .child(
                div().text_size(px(11.)).text_color(theme::fg_dim())
                    .child("连接后命令（可选）：登录后自动执行，如 cd /data/project；执行完进入交互 shell，命令失败也会正常进入。"),
            )
            .child(
                div().text_size(px(11.)).text_color(theme::fg_dim())
                    .child("SFTP 程序路径（可选）：点终端标签栏 SFTP 按钮时拉起的外部工具程序（如 WinSCP.exe），点「浏览…」选择。命令行、用户名、主机、密钥由本连接配置自动拼凑（密钥自动改用 .ppk 后缀）；留空=按钮提示未配置。"),
            );

        div().flex().flex_col().gap_3()
            .child(
                div().flex().gap_3()
                    .child(
                        div().w(px(320.)).flex().flex_col().gap_1().p_3().rounded(px(18.)).bg(theme::bg_soft())
                            .border_1().border_color(theme::border())
                            .child(div().text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(theme::fg_main()).child("已保存连接"))
                            .child(list),
                    )
                    .child(editor),
            )
            .child(
                div().text_size(px(12.)).text_color(theme::fg_dim()).child("Mux / SSH 后端："),
            )
            .child(self.render_setting_rows(9, cx))
    }

    /// 统一行高（26px）的键位列表行渲染，供 uniform_list 按可视范围回调。
    fn render_key_row(&mut self, row: KeyRowKind, cx: &mut Context<Self>) -> AnyElement {
        match row {
            KeyRowKind::Custom(i) => {
                let Some(b) = self.bindings.get(i).cloned() else {
                    return div().h(px(26.)).w_full().into_any_element();
                };
                let is_dup = self.bindings.iter().filter(|x| x.combo() == b.combo()).count() > 1;
                let is_sel = self.selected_binding == Some(i);
                let is_disable_row = b.is_disable();
                let disp = action_display(&b);
                let entity = cx.entity();
                div().h(px(26.)).w_full().flex().items_center().gap_3().px_3().rounded_full()
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(theme::selected_row()))
                    .when(!is_sel, |d| d.bg(theme::bg_panel()))
                    .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                        entity.update(app, |state: &mut ConfigUi, cx| state.select_binding(i, cx));
                    })
                    .child(
                        div().w(px(150.)).text_size(px(12.)).font_family("JetBrains Mono")
                            .text_color(if is_dup {
                                theme::danger()
                            } else if is_disable_row {
                                theme::fg_dim()
                            } else {
                                theme::fg_main()
                            })
                            .child(format!("{}+{}", b.mods.replace('|', "+"), b.key)),
                    )
                    .child(
                        div().text_size(px(12.))
                            .text_color(if is_dup { theme::danger() } else { theme::fg_dim() })
                            .child(disp),
                    )
                    .into_any_element()
            }
            KeyRowKind::Default(j) => {
                let Some((dm, dk, dact)) = keybinds::DEFAULT_BINDINGS
                    .get(j)
                    .map(|(m, k, a)| (m.to_string(), k.to_string(), *a))
                else {
                    return div().h(px(26.)).w_full().into_any_element();
                };
                let combo = (keybinds::norm_mods(&dm), dk.to_lowercase());
                let mut is_disabled = false;
                let mut is_hit = false;
                for b in &self.bindings {
                    if b.combo() == combo {
                        if b.is_disable() {
                            is_disabled = true;
                        } else {
                            is_hit = true;
                        }
                    }
                }
                let is_sel = self.selected_default == Some(j);
                let combo_text = format!("{}+{}", dm.replace('|', "+"), dk);
                let name_cn = default_binding_action_cn(dact);
                let action_text =
                    if is_disabled { format!("{name_cn}（已禁用）") } else { name_cn };
                let entity = cx.entity();
                div().h(px(26.)).w_full().flex().items_center().gap_3().px_3().rounded_full()
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(theme::selected_row()))
                    .when(!is_sel, |d| d.hover(|s| s.bg(theme::bg_soft())))
                    .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                        entity.update(app, |state: &mut ConfigUi, cx| state.select_default(j, cx));
                    })
                    .child(
                        div().w(px(150.)).text_size(px(11.)).font_family("JetBrains Mono")
                            .text_color(if is_sel { theme::fg_main() } else { theme::fg_dim() })
                            .child(combo_text),
                    )
                    .child(
                        div().text_size(px(11.))
                            .text_color(if is_disabled {
                                theme::fg_dim()
                            } else if is_sel {
                                theme::fg_main()
                            } else if is_hit {
                                theme::accent_text()
                            } else {
                                theme::fg_dim()
                            })
                            .child(action_text),
                    )
                    .into_any_element()
            }
            KeyRowKind::Divider => div()
                .h(px(26.)).w_full().flex().items_center()
                .text_size(px(11.)).text_color(theme::fg_dim())
                .child("── 默认键位（可禁用；选中后用删除/恢复） ──")
                .into_any_element(),
            KeyRowKind::EmptyHint => div()
                .h(px(26.)).w_full().flex().items_center()
                .text_size(px(11.)).text_color(theme::fg_dim())
                .child("尚无自定义键位：在下方选动作、录按键，保存时自动入列；也可点「应用绑定」立即生效。")
                .into_any_element(),
        }
    }

    fn render_keys_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        // 自定义行 + 分隔线 +（空提示）+ 默认行混入同一张定高表，
        // 使选中行的自动滚动（scroll_to_item）对两个区域都成立。
        let rows = build_key_rows(&self.bindings, &self.key_filter);
        let row_count = rows.len();
        let scroll_handle = self.keys_list_scroll.clone();
        let list = uniform_list("keys-list", row_count, {
            let entity = cx.entity();
            move |range, _window, app: &mut App| {
                range
                    .filter_map(|ix| rows.get(ix).copied())
                    .map(|row| {
                        entity.update(app, |state: &mut ConfigUi, cx| {
                            state.render_key_row(row, cx)
                        })
                    })
                    .collect::<Vec<_>>()
            }
        })
        .track_scroll(&scroll_handle)
        .h(px(320.))
        .w_full();

        // 编辑器面板：无选中时提示；有选中时显示字段 + 应用/删除
        let capture_label = if self.capture_mode { "请按下组合键… (Esc 取消)" } else { "录入按键" };
        // 编辑器三步布局（用户直觉流程）：①选动作 → ②录按键 → ③应用。
        // 步骤标号直接写在界面上，不需要说明书也能看懂顺序。
        let step_label = |text: &str| {
            div().text_size(px(11.)).text_color(theme::fg_dim()).child(text.to_string())
        };
        // 未选动作时录入区真正禁用：输入框不可聚焦/不可输入（TextInput 禁用态），
        // 「录入按键」按钮点击无响应，整行半透明——流程起点是选动作。
        // 选动作标签或点选列表行后解禁（见 select_action_tag / select_binding）。
        let no_action = self.edit_action.is_none() && self.custom_action.is_none();
        let delete_target = self.delete_target();
        let editor = div().flex().flex_col().gap_2()
            .p_3().rounded(px(18.))
            .bg(theme::bg_soft())
            .border_1().border_color(theme::border())
            .when(self.capture_mode, |d| {
                d.on_key_down(cx.listener(|this, e: &KeyDownEvent, _w, cx| {
                    this.capture_mode = false;
                    if e.keystroke.key != "escape" {
                        let (mods, key) = keystroke_to_wezterm(e);
                        this.set_input(&this.edit_mods_input, &mods, cx);
                        this.set_input(&this.edit_key_input, &key, cx);
                    }
                    cx.notify();
                }))
            })
            .child(step_label("第一步：选择动作"))
            .child(
                div().flex().flex_wrap().gap_1().children(
                    EDITABLE_ACTIONS.iter().enumerate().map(|(idx, (_, _, label))| {
                        let entity = cx.entity();
                        let is_sel = !self.custom_action.is_some() && self.edit_action == Some(idx);
                        div().px_2().py_0p5().rounded_full().cursor_pointer().text_size(px(11.))
                            .when(is_sel, |d| d.bg(theme::accent()).text_color(theme::velvet_ink()).font_weight(gpui::FontWeight::SEMIBOLD))
                            .when(!is_sel, |d| d.bg(theme::bg_panel()).text_color(theme::fg_dim()).border_1().border_color(theme::border()).hover(|s| s.bg(theme::bg_elevated())))
                            .child(*label)
                            .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _: &mut Window, app: &mut App| {
                                entity.update(app, |state: &mut ConfigUi, cx| state.select_action_tag(idx, cx));
                            })
                    }),
                ),
            )
            .when_some(self.custom_action.clone(), |d, ca: (String, String)| {
                d.child(
                    div().text_size(px(11.)).text_color(theme::fg_dim())
                        .child(format!("当前选中行的动作「{}」不在上方清单里，点选任一动作会覆盖它", ca.0)),
                )
            })
            .child(step_label("第二步：录入按键（点按钮后直接按组合键）"))
            .child(
                div().flex().items_center().gap_2()
                    .opacity(if no_action { 0.5 } else { 1.0 })
                    .child(lbl("修饰键"))
                    .child(self.input(&self.edit_mods_input))
                    .child(lbl("键名"))
                    .child(self.input(&self.edit_key_input))
                    .child(
                        div().px_3().py_1().rounded_full().cursor_pointer()
                            .bg(if self.capture_mode { theme::accent() } else { theme::bg_elevated() })
                            .border_1().border_color(if self.capture_mode { theme::accent_hover() } else { theme::border() })
                            .text_size(px(12.))
                            .text_color(if self.capture_mode { theme::velvet_ink() } else { theme::fg_main() })
                            .child(capture_label)
                            // 未选动作时禁用：不挂点击事件，按钮点不动
                            .when(!no_action, |d| {
                                d.on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| {
                                    this.capture_mode = !this.capture_mode;
                                    // 按键事件只沿焦点路径冒泡:不聚焦时容器的 on_key_down
                                    // 截不到任何键,用户就得先手动点一下输入框——进入捕获态
                                    // 直接聚焦键名框,按下组合键即被截获。
                                    if this.capture_mode {
                                        if let Some(input) = &this.edit_key_input {
                                            let handle = input.read(cx).focus_handle(cx);
                                            window.focus(&handle, cx);
                                        }
                                    }
                                    cx.notify();
                                }))
                            }),
                    ),
            )
            .child(step_label("第三步：应用或删除绑定"))
            .child(
                div().flex().gap_2()
                    // 「应用绑定」= 旧「添加键绑定」/「应用修改」的合体：
                    // 按动作 (name+arg) 找现有行 → 覆盖；找不到 → 追加。
                    .child(btn("应用绑定", cx.listener(|this, _: &MouseDownEvent, _, cx| this.apply_binding(cx))))
                    // 删除按钮仅在存在可删对象（高亮选中行）时出现：
                    // 自定义行→「删除绑定」移除；默认键→「删除绑定」= 写入禁用占位，
                    // 已禁用的默认键则显示「恢复默认」= 移除禁用占位。
                    .when_some(delete_target, |d, target| {
                        let label = match target {
                            DeleteTarget::DefaultRestore(_) => "恢复默认",
                            _ => "删除绑定",
                        };
                        d.child(
                            div().px_3().py_1().rounded_full().cursor_pointer()
                                .bg(theme::bg_elevated())
                                .border_1().border_color(theme::border())
                                .text_size(px(12.)).text_color(theme::fg_main())
                                .child(label)
                                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| this.delete_binding(cx))),
                        )
                    }),
            );

        div().flex().flex_col().gap_3()
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _w, cx| {
                // 兜底：捕获态下即使焦点在输入框，也在标签页层截获
                if this.capture_mode {
                    this.capture_mode = false;
                    if e.keystroke.key != "escape" {
                        let (mods, key) = keystroke_to_wezterm(e);
                        this.set_input(&this.edit_mods_input, &mods, cx);
                        this.set_input(&this.edit_key_input, &key, cx);
                    }
                    cx.notify();
                }
            }))
            .child(
                div().flex().items_center().gap_2()
                    .child(div().w(px(120.)).text_size(px(13.)).text_color(theme::fg_main()).child("搜索"))
                    .child(self.input(&self.key_search)),
            )
            .child(list)
            .child(editor)
    }
}

fn lbl(text: &str) -> impl IntoElement {
    div().w(px(60.)).text_size(px(12.)).text_color(theme::fg_main()).child(text.to_string())
}

/// 颜色字面量校验：#RGB / #RRGGBB / #RRGGBBAA，或纯字母的命名色
/// （wezterm 接受 X11 颜色名，如 red/tomato）。裸十六进制、符号、
/// 中文等无法确认有效的形式拦下——它们会发射非法 Lua 使配置加载失败。
fn is_valid_color(s: &str) -> bool {
    if let Some(hex) = s.strip_prefix('#') {
        return matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    !s.is_empty() && s.len() <= 30 && s.chars().all(|c| c.is_ascii_alphabetic())
}

/// Int/Float/Str/List 类设置用文本输入；Bool 用开关、Enum 用分段选择渲染。
fn setting_kind_needs_input(kind: Kind) -> bool {
    matches!(kind, Kind::Int { .. } | Kind::Float { .. } | Kind::Str | Kind::List)
}

fn btn(text: &str, listener: impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static) -> impl IntoElement {
    div().px_3().py_1().rounded_full().cursor_pointer()
        .bg(theme::bg_elevated())
        .border_1().border_color(theme::border())
        .text_size(px(12.)).text_color(theme::fg_main())
        .hover(|s| s.bg(theme::silk_cream()))
        .child(text.to_string())
        .on_mouse_down(MouseButton::Left, move |e, w, app| listener(e, w, app))
}

/// 列表行内的小箭头按钮（↑/↓ 排序用）。enabled=false 时只保留灰色箭头，
/// 不显示按钮底色与手型光标；监听仍在，由 move_ssh 的边界检查兜底。
fn arrow_btn(
    text: &'static str,
    enabled: bool,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div().w(px(20.)).h(px(20.)).flex().items_center().justify_center()
        .rounded_full()
        .text_size(px(12.))
        .text_color(if enabled { theme::fg_main() } else { theme::fg_dim() })
        .when(enabled, |d| d.cursor_pointer().bg(theme::bg_elevated()))
        .child(text.to_string())
        .on_mouse_down(MouseButton::Left, move |e, w, app| listener(e, w, app))
}

/// 修饰键自由文本 → 规范形式（分隔符 + / | 皆可，令牌大小写不敏感）。
/// 无法识别的令牌返回 Err(原文)，绝不让垃圾文本写进配置（否则快捷键永不生效）。
fn normalize_mods(s: &str) -> Result<String, String> {
    let mut parts: Vec<&'static str> = vec![];
    for token in s.split(['|', '+']) {
        let t = token.trim();
        if t.is_empty() {
            continue;
        }
        let canonical = match t.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "CTRL",
            "shift" => "SHIFT",
            "alt" | "option" | "opt" => "ALT",
            "super" | "cmd" | "command" | "win" | "windows" | "meta" => "SUPER",
            other => return Err(other.to_string()),
        };
        if !parts.contains(&canonical) {
            parts.push(canonical);
        }
    }
    Ok(parts.join("|"))
}

/// 键名自由文本 → 规范形式：常见特殊键大小写不敏感映射（含录入器产出的
/// gpui 小写名与用户手输的变体），F1-F24 规范大小写；其余原样保留。
/// 含空白或非 ASCII（如中文）直接报错——这类值写进配置后快捷键永不生效。
fn normalize_key(s: &str) -> Result<String, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("键名为空，请填写或点「录入按键」按物理组合键录入".into());
    }
    if t.chars().any(|c| c.is_whitespace() || !c.is_ascii()) {
        return Err(format!("键名「{t}」无法识别，请点「录入按键」按物理组合键录入"));
    }
    let lower = t.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "left" | "leftarrow" => "LeftArrow",
        "right" | "rightarrow" => "RightArrow",
        "up" | "uparrow" => "UpArrow",
        "down" | "downarrow" => "DownArrow",
        "enter" | "return" => "Enter",
        "escape" | "esc" => "Escape",
        "space" => "Space",
        "tab" => "Tab",
        "backspace" => "Backspace",
        "delete" | "del" => "Delete",
        "insert" | "ins" => "Insert",
        "home" => "Home",
        "end" => "End",
        "pageup" | "pgup" => "PageUp",
        "pagedown" | "pgdn" => "PageDown",
        other => {
            if let Some(n) = other.strip_prefix('f') {
                if let Ok(num) = n.parse::<u32>() {
                    if (1..=24).contains(&num) {
                        return Ok(format!("F{num}"));
                    }
                }
            }
            return Ok(t.to_string());
        }
    };
    Ok(canonical.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_display_maps_special_keys() {
        assert_eq!(key_display("left"), "LeftArrow");
        assert_eq!(key_display("pagedown"), "PageDown");
        assert_eq!(key_display("c"), "c");
    }

    #[test]
    fn keystroke_maps_modifiers() {
        use gpui::Keystroke;
        let ks = Keystroke::parse("ctrl-shift-c").unwrap();
        let e = KeyDownEvent { keystroke: ks, is_held: false, prefer_character_input: false };
        let (mods, key) = keystroke_to_wezterm(&e);
        assert_eq!(mods.split('|').collect::<Vec<_>>().len(), 2);
        assert_eq!(key, "c");
    }

    #[test]
    fn normalize_mods_canonicalizes_free_text() {
        assert_eq!(normalize_mods("alt").unwrap(), "ALT");
        assert_eq!(normalize_mods("ctrl+shift").unwrap(), "CTRL|SHIFT");
        assert_eq!(normalize_mods("CTRL | SHIFT").unwrap(), "CTRL|SHIFT");
        assert_eq!(normalize_mods("win").unwrap(), "SUPER");
        assert_eq!(normalize_mods("").unwrap(), "");
        assert!(normalize_mods("向右").is_err());
    }

    #[test]
    fn normalize_key_canonicalizes_free_text() {
        assert_eq!(normalize_key("right").unwrap(), "RightArrow");
        assert_eq!(normalize_key("RightArrow").unwrap(), "RightArrow");
        assert_eq!(normalize_key("esc").unwrap(), "Escape");
        assert_eq!(normalize_key("f12").unwrap(), "F12");
        assert_eq!(normalize_key("c").unwrap(), "c");
        assert!(normalize_key("").is_err());
        assert!(normalize_key("向右").is_err());
    }

    #[test]
    fn color_validation_accepts_wezterm_forms() {
        assert!(is_valid_color("#1b1d2e"));
        assert!(is_valid_color("#fff"));
        assert!(is_valid_color("#1b1d2e80"));
        assert!(is_valid_color("red"));
        assert!(!is_valid_color(""));
        assert!(!is_valid_color("1b1d2e"));
        assert!(!is_valid_color("#xyz"));
        assert!(!is_valid_color("红色"));
    }
}

const GROUPS: &[&str] = &[
    "字体与光标", "配色", "窗口外观", "标签栏", "启动与默认行为", "终端行为", "鼠标与选择",
    "键绑定", "SSH 连接", "关于",
];

impl Render for ConfigUi {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::bg_base())
            .text_color(theme::fg_main())
            // Tab/Shift+Tab 移动焦点;gpui 的 focus_next/prev 到序列末尾不环绕,
            // 这里补常规对话框的循环语义(焦点没变=已到头,blur 后再走一次=回绕)
            .on_action(cx.listener(|_, _: &MoveFocusNext, window, cx| {
                let before = window.focused(cx);
                window.focus_next(cx);
                if window.focused(cx) == before && before.is_some() {
                    // gpui 0.62 起 blur 需要传入 App 上下文
                    window.blur(cx);
                    window.focus_next(cx);
                }
            }))
            .on_action(cx.listener(|_, _: &MoveFocusPrev, window, cx| {
                let before = window.focused(cx);
                window.focus_prev(cx);
                if window.focused(cx) == before && before.is_some() {
                    window.blur(cx);
                    window.focus_prev(cx);
                }
            }))
            .child(self.render_action_bar(cx))
            .when(self.error.is_some(), |d| {
                d.child(
                    div()
                        .w_full()
                        .px(px(24.))
                        .py_2()
                        .bg(theme::danger())
                        .text_color(theme::silk_cream())
                        .text_size(px(12.))
                        .child(self.error.clone().unwrap_or_default()),
                )
            })
            .child(
                div().flex_1().min_h_0().flex()
                    .child(self.render_sidebar(cx))
                    .child(self.render_content(cx))
            )
    }
}

/// TextInput 内容变化 → 表单 的单向观察者。apply 内部只在值真正变化时写 form/dirty，
/// 因此 sync_inputs 反向回填内容不会触发额外脏计数，天然无环。
fn observe_input(
    entity: &Entity<TextInput>,
    cx: &mut Context<ConfigUi>,
    mut apply: impl FnMut(&mut ConfigUi, &str, &mut Context<ConfigUi>) + 'static,
) {
    cx.observe(entity, move |this, e: Entity<TextInput>, cx| {
        let content = e.read(cx).content.to_string();
        apply(this, &content, cx);
        cx.notify();
    })
    .detach();
}

fn fmt_load_error(e: &LoadError) -> String {
    let mut s = format!("配置加载失败（第 {} 行）：{}", e.line.unwrap_or(0), e.message);
    for w in &e.warnings {
        s.push_str(&format!("\n警告：{w}"));
    }
    s
}

/// Windows 平台把 RGBA 图标设到 gpui 窗口。gpui 的 `WindowOptions.icon` 注释为
/// "X11 only" 在 Windows 不生效，故窗口创建后裸调 Win32：基于 wezterm `window::os::windows::WindowOps::set_icon`
/// 同样的实现思路（CreateDIBSection + CreateIconIndirect + SendMessage WM_SETICON）。
#[cfg(windows)]
fn set_window_icon(window: &Window, rgba: &image::RgbaImage) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winapi::shared::windef::HWND;

    let raw = match HasWindowHandle::window_handle(window) {
        Ok(h) => h,
        Err(_) => return,
    };
    let hwnd: HWND = match raw.as_raw() {
        RawWindowHandle::Win32(h) => h.hwnd.get() as HWND,
        _ => return,
    };
    if hwnd.is_null() {
        return;
    }

    let width = rgba.width() as i32;
    let height = rgba.height() as i32;
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = width;
    bi.bmiHeader.biHeight = -height; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;

    let mut bits: *mut u8 = std::ptr::null_mut();
    let hdc = unsafe { GetDC(hwnd) };
    let hbitmap = unsafe {
        CreateDIBSection(
            hdc,
            &bi,
            DIB_RGB_COLORS,
            &mut bits as *mut _ as *mut _,
            null_mut(),
            0,
        )
    };
    unsafe { ReleaseDC(hwnd, hdc) };

    if hbitmap.is_null() {
        return;
    }

    // image::RgbaImage is straight RGBA; Windows 32-bit DIB 期望 BGRA 且需要 pre-multiplied alpha
    let (w, h) = rgba.dimensions();
    let src = rgba.as_raw();
    unsafe {
        for y in 0..h {
            for x in 0..w {
                let s = ((y * w + x) as usize) * 4;
                let r = src[s] as u32;
                let g = src[s + 1] as u32;
                let b = src[s + 2] as u32;
                let a = src[s + 3];
                *bits.add(s) = ((b * a as u32) / 255) as u8;
                *bits.add(s + 1) = ((g * a as u32) / 255) as u8;
                *bits.add(s + 2) = ((r * a as u32) / 255) as u8;
                *bits.add(s + 3) = a;
            }
        }
    }

    let hmask = unsafe { CreateBitmap(width, height, 1, 1, null_mut()) };

    let mut icon_info: ICONINFO = unsafe { std::mem::zeroed() };
    icon_info.fIcon = TRUE;
    icon_info.hbmColor = hbitmap as _;
    icon_info.hbmMask = hmask as _;

    let hicon: HICON = unsafe { CreateIconIndirect(&mut icon_info) };

    unsafe {
        DeleteObject(hbitmap as _);
        DeleteObject(hmask as _);
    }

    if !hicon.is_null() {
        // WM_SETICON 的 ICON_BIG/ICON_SMALL 都设，标题栏 + 任务栏都生效
        unsafe {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, hicon as isize);
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, hicon as isize);
        }
    }
}

#[cfg(not(windows))]
fn set_window_icon(_window: &Window, _rgba: &image::RgbaImage) {
    // non-Windows: gpui 走 X11/Wayland，WindowOptions.icon 已处理
}

/// Windows 原生「打开文件」对话框（comdlg32 GetOpenFileNameW）。
/// 返回用户选中的文件路径；取消/失败返回 None。
/// 注：经典样式对话框（非 Vista 新样式），对本场景足够。
#[cfg(windows)]
fn pick_file_win32(window: &Window, title: &str) -> Option<String> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winapi::shared::windef::HWND;
    use winapi::um::commdlg::{GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_HIDEREADONLY, OFN_PATHMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW};

    let raw = HasWindowHandle::window_handle(window).ok()?;
    let hwnd: HWND = match raw.as_raw() {
        RawWindowHandle::Win32(h) => h.hwnd.get() as HWND,
        _ => return None,
    };

    let mut title_w: Vec<u16> = title.encode_utf16().collect();
    title_w.push(0);
    let filter_w: Vec<u16> = "所有文件\0*.*\0\0"
        .encode_utf16()
        .collect();
    // 双 NUL 结尾由末尾 \0\0 保证
    let mut file_buf = [0u16; 1024];

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.Flags = OFN_EXPLORER | OFN_HIDEREADONLY | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    let _ = OFN_ALLOWMULTISELECT; // 抑制未使用警告（未启用多选）

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == winapi::shared::minwindef::TRUE {
        let len = file_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(file_buf.len());
        let path = String::from_utf16_lossy(&file_buf[..len]);
        if path.is_empty() {
            None
        } else {
            Some(path)
        }
    } else {
        None
    }
}

#[cfg(not(windows))]
fn pick_file_win32(_window: &Window, _title: &str) -> Option<String> {
    // non-Windows：未实现（当前仅 Windows 分发）
    None
}

/// 加载 wezterm 出厂默认 config 的 JSON 快照。GUI 始终以「与默认不同的字段」为 diff 基准，
/// 避免每次保存都把全表 dump 出来。
fn load_default_snapshot() -> serde_json::Value {
    let src = "return {}\n";
    match load_from_source(src, std::path::Path::new("defaults.lua")) {
        Ok(loaded) => {
            let json = config_to_json(&loaded.config);
            if json.is_null() {
                serde_json::json!({})
            } else {
                json
            }
        }
        Err(_) => serde_json::json!({}),
    }
}
