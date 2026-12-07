use anyhow::{anyhow, bail, Context};
use config::keyassignment::SpawnCommand;
use config::TermConfig;
use mux::activity::Activity;
use mux::domain::SplitSource;
use mux::tab::SplitRequest;
use mux::window::WindowId as MuxWindowId;
use mux::Mux;
use portable_pty::CommandBuilder;
use std::sync::Arc;
use wezterm_term::TerminalSize;

#[derive(Copy, Debug, Clone, Eq, PartialEq)]
pub enum SpawnWhere {
    NewWindow,
    NewTab,
    SplitPane(SplitRequest),
}

pub fn spawn_command_impl(
    spawn: &SpawnCommand,
    spawn_where: SpawnWhere,
    size: TerminalSize,
    src_window_id: Option<MuxWindowId>,
    term_config: Arc<TermConfig>,
) {
    let spawn = spawn.clone();

    promise::spawn::spawn(async move {
        if let Err(err) =
            spawn_command_internal(spawn, spawn_where, size, src_window_id, term_config).await
        {
            log::error!("Failed to spawn: {:#}", err);
            // 失败必须可见：此前只写日志，UI 上表现为「点了没反应、退回原来的标签」，
            // 用户无法区分是程序没启动还是界面卡住。错误链已含域名/命令/cwd
            // （见 mux::Mux::spawn_tab_or_window 的 with_context）。
            wezterm_toast_notification::persistent_toast_notification(
                "启动失败",
                &format!("{err:#}"),
            );
        }
    })
    .detach();
}

pub async fn spawn_command_internal(
    spawn: SpawnCommand,
    spawn_where: SpawnWhere,
    size: TerminalSize,
    src_window_id: Option<MuxWindowId>,
    term_config: Arc<TermConfig>,
) -> anyhow::Result<()> {
    // 提权请求：转交一个新启动的管理员 GUI 实例处理。
    // ConPTY 句柄无法跨完整性级别复用，tab 内"原地提权"在架构上不可行；
    // 提权实例自己创建的 ConPTY+shell 天然继承管理员令牌，
    // 其所有 tab 都会被 is_elevated 检测命中并显示「(管理员)」标题前缀。
    if spawn.elevate {
        // 提权依赖 ShellExecuteW runas（Windows 专有），必须用编译期 cfg
        // 门控：cfg!(windows) 是运行时布尔，Linux 构建仍会对块内引用的
        // #[cfg(windows)] 函数做类型检查而导致编译失败。
        #[cfg(windows)]
        {
            if spawn.domain != config::keyassignment::SpawnTabDomain::CurrentPaneDomain {
                anyhow::bail!("elevate 不支持与非本机域组合使用");
            }
            spawn_elevated_instance(&spawn)?;
            return Ok(());
        }
        #[cfg(not(windows))]
        {
            log::warn!("elevate 仅在 Windows 上生效，已忽略");
        }
    }

    let mux = Mux::get();
    let activity = Activity::new();

    let current_pane_id = match src_window_id {
        Some(window_id) => {
            if let Some(tab) = mux.get_active_tab_for_window(window_id) {
                tab.get_active_pane().map(|p| p.pane_id())
            } else {
                None
            }
        }
        None => None,
    };

    let cwd = if let Some(cwd) = spawn.cwd.as_ref() {
        Some(cwd.to_str().map(|s| s.to_owned()).ok_or_else(|| {
            anyhow!(
                "Domain::spawn requires that the cwd be unicode in {:?}",
                cwd
            )
        })?)
    } else {
        None
    };

    let cmd_builder = match (
        spawn.args.as_ref(),
        spawn.cwd.as_ref(),
        spawn.set_environment_variables.is_empty(),
    ) {
        (None, None, true) => None,
        _ => {
            let mut builder = spawn
                .args
                .as_ref()
                .map(|args| CommandBuilder::from_argv(args.iter().map(Into::into).collect()))
                .unwrap_or_else(CommandBuilder::new_default_prog);
            for (k, v) in spawn.set_environment_variables.iter() {
                builder.env(k, v);
            }
            if let Some(cwd) = &spawn.cwd {
                builder.cwd(cwd);
            }
            Some(builder)
        }
    };

    let workspace = mux.active_workspace().clone();

    // 在 move 出 spawn 的字段之前先算好标签前缀（borrow 整条命令）。
    let title_prefix = spawn.resolved_tab_title_prefix();

    match spawn_where {
        SpawnWhere::SplitPane(direction) => {
            let src_window_id = match src_window_id {
                Some(id) => id,
                None => anyhow::bail!("no src window when splitting a pane?"),
            };
            if let Some(tab) = mux.get_active_tab_for_window(src_window_id) {
                let pane = tab
                    .get_active_pane()
                    .ok_or_else(|| anyhow!("tab to have a pane"))?;

                log::trace!("doing split_pane");
                let (pane, _size) = mux
                    .split_pane(
                        // tab.tab_id(),
                        pane.pane_id(),
                        direction,
                        SplitSource::Spawn {
                            command: cmd_builder,
                            command_dir: cwd,
                        },
                        spawn.domain,
                    )
                    .await
                    .context("split_pane")?;
                pane.set_config(term_config);
            } else {
                bail!("there is no active tab while splitting pane!?");
            }
        }
        _ => {
            let (tab, pane, window_id) = mux
                .spawn_tab_or_window(
                    match spawn_where {
                        SpawnWhere::NewWindow => None,
                        _ => src_window_id,
                    },
                    spawn.domain,
                    cmd_builder,
                    cwd,
                    size,
                    current_pane_id,
                    workspace,
                    spawn.position,
                )
                .await
                .context("spawn_tab_or_window")?;

            // 从启动菜单项打开的标签，记录其菜单标题推导出的短前缀，
            // 在标签栏渲染为 `[前缀] 标题`（见 tabbar 的 compute_tab_title）。
            if let Some(prefix) = title_prefix {
                tab.set_title_prefix(Some(prefix));
            }

            // If it was created in this window, it copies our handlers.
            // Otherwise, we'll pick them up when we later respond to
            // the new window being created.
            if Some(window_id) == src_window_id {
                pane.set_config(term_config);
            }
        }
    };

    drop(activity);

    Ok(())
}

/// 以管理员身份启动一个新的 OrcaTerm GUI 实例来处理提权 spawn 请求。
/// 按 Windows 命令行规则给一个参数加引号（即 `CommandLineToArgvW` 的解析口径）。
///
/// 除了把 `"` 转义成 `\"`，关键在**结尾反斜杠**要翻倍：`"D:\"` 里的 `\"` 会被
/// 当成转义引号，引号配对从此错乱，后面的参数也会跟着坏（克隆盘根目录、
/// 或以反斜杠结尾的目录时必走这一条）。
#[cfg_attr(not(windows), allow(dead_code))]
fn quote_win_arg(arg: &str) -> String {
    let mut escaped = String::with_capacity(arg.len() + 2);
    let mut backslashes = 0usize;

    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                // 引号前的反斜杠需翻倍，再加一个转义引号本身
                escaped.push_str(&"\\".repeat(backslashes * 2 + 1));
                escaped.push('"');
                backslashes = 0;
            }
            _ => {
                escaped.push_str(&"\\".repeat(backslashes));
                escaped.push(c);
                backslashes = 0;
            }
        }
    }
    // 结尾反斜杠紧邻闭合引号，同样翻倍
    escaped.push_str(&"\\".repeat(backslashes * 2));
    format!("\"{escaped}\"")
}

/// 用 `ShellExecuteW` 的 runas 动词触发 UAC；用户确认后新实例以管理员
/// 令牌运行，其 spawn 的 shell 天然继承管理员令牌。使用 --always-new-process 避免
/// 新实例把请求回投给本（未提权）实例。
#[cfg(windows)]
fn spawn_elevated_instance(spawn: &SpawnCommand) -> anyhow::Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use winapi::um::shellapi::ShellExecuteW;
    use winapi::um::winuser::SW_SHOWNORMAL;

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    // 提权走 orca-term.exe 的 start 子命令（它会再拉起 GUI）；
    // --always-new-process 保证不回连本实例（它是 start 的选项，须置于 start 之后）。
    let cli = match std::env::current_exe() {
        Ok(exe) => exe.with_file_name("orca-term.exe"),
        Err(err) => anyhow::bail!("无法定位当前 exe：{err}"),
    };

    let mut params = String::from("start --always-new-process");
    // 把菜单标题推导出的标签前缀传给新的管理员实例，让它的首个标签
    // 也能显示 `[Admin CMD]` / `[Admin PowerShell]` 之类的前缀。
    if let Some(prefix) = spawn.resolved_tab_title_prefix() {
        params.push_str(" --tab-title-prefix ");
        params.push_str(&quote_win_arg(&prefix));
    }
    // 工作目录也要传给新的管理员实例：`ShellExecuteW` 的 lpDirectory 没设，
    // 不带 `--cwd` 的话管理员 tab 会落在本进程的 cwd，而不是源 tab 的目录。
    if let Some(cwd) = &spawn.cwd {
        params.push_str(" --cwd ");
        params.push_str(&quote_win_arg(&cwd.to_string_lossy()));
    }
    if let Some(args) = &spawn.args {
        if !args.is_empty() {
            // 参数中可能含空格、引号、结尾反斜杠，统一走 quote_win_arg
            let quoted: Vec<String> = args.iter().map(|a| quote_win_arg(a)).collect();
            params.push_str(" -- ");
            params.push_str(&quoted.join(" "));
        }
    }

    let verb = wide("runas");
    let file = wide(cli.to_string_lossy().as_ref());
    let parameters = wide(&params);

    // ShellExecuteW 需要在有消息循环的线程外调用也没问题，但 UAC 提权
    // 要求调用进程具有可交互的窗口站；GUI 线程满足条件。
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            parameters.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // 返回值 <=32 表示失败（含 SE_ERR_ACCESSDENIED=5：用户取消 UAC）
    if result as i32 <= 32 {
        let code = result as i32;
        if code == 5 {
            log::warn!("用户取消了管理员授权（UAC）");
        } else {
            log::error!("ShellExecuteW runas 失败，错误码 {code}");
        }
    }
    Ok(())
}

/// 执行一条完整的命令行（SFTP 外部工具等"快捷方式式"命令），如
/// `"D:\Program Files (x86)\WinSCP\WinSCP.exe" "会话名" /Desktop`。
/// 拆分规则与 CreateProcess 一致：带引号的 exe 取到配对引号，否则取首个
/// 空格前的段；其余为参数。用 ShellExecuteW「open」拉起（解析 PATH、
/// 无控制台窗口、目录式协议处理器也能走）。
#[cfg(windows)]
pub fn shell_execute_command_line(command: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use winapi::um::combaseapi::{CoInitializeEx, CoUninitialize};
    use winapi::um::objbase::COINIT_APARTMENTTHREADED;
    use winapi::um::shellapi::ShellExecuteW;
    use winapi::um::winuser::SW_SHOWNORMAL;

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    let command = command.trim();
    let (file, parameters) = if let Some(rest) = command.strip_prefix('"') {
        match rest.find('"') {
            Some(end) => (&rest[..end], rest[end + 1..].trim_start()),
            None => (command, ""),
        }
    } else {
        match command.split_once(' ') {
            Some((exe, rest)) => (exe, rest.trim_start()),
            None => (command, ""),
        }
    };
    if file.is_empty() {
        log::error!("SFTP 命令为空，无法执行：{command:?}");
        return;
    }

    let verb = wide("open");
    let file_w = wide(file);
    let params_w = wide(parameters);
    let command = command.to_string();
    // ShellExecuteW 严禁在 UI 线程同步调用：其内部的 COM 激活/SmartScreen 检查
    // 会向调用线程的窗口同步派发消息（重入 wnd_proc），与外层点击处理器持有的
    // RefCell borrow 冲突，panic 后整进程退出（SSH 输出活跃时点 SFTP 必现）。
    // 挪到无窗口的工作线程执行，重入无从发生；线程随调用返回即结束。
    std::thread::spawn(move || unsafe {
        let hr = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
        if hr < 0 {
            log::error!("SFTP 命令执行失败（COM 初始化 {hr:#x}）：{command}");
            return;
        }
        let result = ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file_w.as_ptr(),
            params_w.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
        if result as i32 <= 32 {
            log::error!(
                "SFTP 命令执行失败（ShellExecuteW 错误码 {}）：{command}",
                result as i32
            );
        }
        CoUninitialize();
    });
}

#[cfg(not(windows))]
pub fn shell_execute_command_line(_command: &str) {
    log::error!("SFTP 外部工具命令仅支持 Windows");
}

#[cfg(test)]
mod tests {
    use super::quote_win_arg;

    /// 回归：提权克隆靠 `start --cwd "<dir>" -- <args>` 传递工作目录，
    /// 命令行引号必须按 CommandLineToArgvW 的口径生成。
    #[test]
    fn quote_win_arg_matches_commandlinetoargvw() {
        // 普通路径：只加外层引号
        assert_eq!(quote_win_arg(r"D:\Tools\a b"), r#""D:\Tools\a b""#);
        // 盘根：结尾反斜杠要翻倍，否则会吃掉闭合引号
        assert_eq!(quote_win_arg(r"D:\"), r#""D:\\""#);
        // 裸引号要转义
        assert_eq!(quote_win_arg(r#"a"b"#), r#""a\"b""#);
        // 反斜杠紧邻引号：反斜杠翻倍后再转义引号本身
        assert_eq!(quote_win_arg(r#"a\"b"#), r#""a\\\"b""#);
        // starship 的 -Command 串里有单引号和反斜杠，只加外层引号
        assert_eq!(
            quote_win_arg(r"$sd = Join-Path $d 'starship\'"),
            r#""$sd = Join-Path $d 'starship\'""#
        );
        assert_eq!(quote_win_arg(""), r#""""#);
    }
}
