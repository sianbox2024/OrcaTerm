//! Orca Silk：由参考色卡提取的统一视觉主题。
//!
//! 五个原始色值严格取自图片：
//! - Silk Cream `#EBD9B6`：暖奶油主画布 / 深色背景上的文字
//! - Fan Aqua `#62C5BE`：主强调色（选中、主按钮、焦点）
//! - Display Blue `#467EA7`：次强调色（滑块圆点、链接、渐变层次）
//! - Vermilion `#DD694E`：警示与未保存提示
//! - Velvet Ink `#48444B`：墨色文字、侧边栏与外框
//!
//! 其余函数是这五个颜色派生的界面语义色（浅色纸面、边框、禁用态等），
//! 不引入与色卡无关的蓝色/灰色体系。

use gpui::{Rgba, rgb, rgba};

pub const SILK_CREAM: u32 = 0xEBD9B6;
pub const FAN_AQUA: u32 = 0x62C5BE;
pub const DISPLAY_BLUE: u32 = 0x467EA7;
pub const VERMILION: u32 = 0xDD694E;
pub const VELVET_INK: u32 = 0x48444B;

/// Silk Cream 的浅色纸面版本，用于卡片上的输入框、列表与浮层。
pub const SILK_LIGHT: u32 = 0xF8EDD5;
/// Silk Cream 的柔和版本，用于编辑器面板等需要与主画布区分的区域。
pub const SILK_SOFT: u32 = 0xF2E3C4;
/// Silk Cream 的加深版本，用于关闭态开关轨道、禁用按钮等。
pub const SILK_DEEP: u32 = 0xD7BF95;
/// Velvet Ink 的深色版本，用于窗口最外层的暗色边框。
pub const INK_DEEP: u32 = 0x2D2B32;
/// 奶油底上的次级文字：由 Velvet Ink 调浅以保证可读性。
pub const INK_SOFT: u32 = 0x5F5963;
/// 奶油底上的描边。
pub const CREAM_LINE: u32 = 0xCBB28A;
/// Fan Aqua 的加深版本，用于打开态开关轨道等需要更强对比的填充。
pub const AQUA_DEEP: u32 = 0x2F7E79;
/// Fan Aqua 的提亮版本，仅用于 hover。
pub const AQUA_BRIGHT: u32 = 0x84DAD3;
/// Display Blue 的深色版本，用于奶油底上的链接/强调文字，保证对比度。
pub const BLUE_TEXT: u32 = 0x2E5877;
/// Vermilion 的深色版本，用于奶油底上的错误文字与警示条。
pub const VERMILION_DEEP: u32 = 0xAA4733;

/// 色卡上的一个原始颜色，同时驱动侧栏图例与「关于」页的展示卡片。
pub struct PaletteSwatch {
    pub name: &'static str,
    pub role: &'static str,
    pub hex: &'static str,
    pub color: u32,
    /// 该底色上是否使用 Velvet Ink 深色文字（否则使用 Silk Cream 浅色文字）。
    pub dark_text: bool,
}

/// 与参考图同序：Silk Cream → Fan Aqua → Display Blue → Vermilion → Velvet Ink。
pub const ORCA_PALETTE: [PaletteSwatch; 5] = [
    PaletteSwatch {
        name: "Silk Cream",
        role: "丝缎奶油 · 主画布",
        hex: "#EBD9B6",
        color: SILK_CREAM,
        dark_text: true,
    },
    PaletteSwatch {
        name: "Fan Aqua",
        role: "扇贝水青 · 主强调色",
        hex: "#62C5BE",
        color: FAN_AQUA,
        dark_text: true,
    },
    PaletteSwatch {
        name: "Display Blue",
        role: "展示蓝 · 次强调色",
        hex: "#467EA7",
        color: DISPLAY_BLUE,
        dark_text: false,
    },
    PaletteSwatch {
        name: "Vermilion",
        role: "朱砂橘 · 警示与点缀",
        hex: "#DD694E",
        color: VERMILION,
        dark_text: false,
    },
    PaletteSwatch {
        name: "Velvet Ink",
        role: "丝绒墨 · 文字与边框",
        hex: "#48444B",
        color: VELVET_INK,
        dark_text: false,
    },
];

// ---------- 五个原始色 ----------

pub fn silk_cream() -> Rgba {
    rgb(SILK_CREAM)
}
pub fn silk_light() -> Rgba {
    rgb(SILK_LIGHT)
}
pub fn fan_aqua() -> Rgba {
    rgb(FAN_AQUA)
}
pub fn display_blue() -> Rgba {
    rgb(DISPLAY_BLUE)
}
pub fn vermilion() -> Rgba {
    rgb(VERMILION)
}
pub fn velvet_ink() -> Rgba {
    rgb(VELVET_INK)
}

// ---------- 语义色 ----------

/// 窗口外框 / 顶栏底色：比 Velvet Ink 再深一阶，让奶油主卡片浮起来。
pub fn bg_base() -> Rgba {
    rgb(INK_DEEP)
}
/// 奶油主画布（配置内容卡片）。
pub fn bg_panel() -> Rgba {
    rgb(SILK_CREAM)
}
/// 侧边栏与品牌区：Velvet Ink。
pub fn bg_sidebar() -> Rgba {
    rgb(VELVET_INK)
}
/// 奶油底上的输入框、列表行、次级按钮。
pub fn bg_elevated() -> Rgba {
    rgb(SILK_LIGHT)
}
/// 奶油底上的柔和分区（编辑器面板等）。
pub fn bg_soft() -> Rgba {
    rgb(SILK_SOFT)
}
/// 奶油底上的常规描边。
pub fn border() -> Rgba {
    rgb(CREAM_LINE)
}
/// 深色顶栏 / 侧栏上的浅色描边（Silk Cream 15%）。
pub fn border_on_dark() -> Rgba {
    rgba(0xEBD9B626)
}
/// 深色侧栏上的弱背景块（Silk Cream 8%）。
pub fn surface_on_dark() -> Rgba {
    rgba(0xEBD9B614)
}
/// 奶油底上的主文字：Velvet Ink。
pub fn fg_main() -> Rgba {
    rgb(VELVET_INK)
}
/// 奶油底上的次级文字。
pub fn fg_dim() -> Rgba {
    rgb(INK_SOFT)
}
/// 深色顶栏 / 侧栏上的主文字：Silk Cream。
pub fn fg_on_dark() -> Rgba {
    rgb(SILK_CREAM)
}
/// 深色顶栏 / 侧栏上的次级文字（Silk Cream 72%）。
pub fn fg_on_dark_dim() -> Rgba {
    rgba(0xEBD9B6B8)
}
/// 主强调色：Fan Aqua 填充。
pub fn accent() -> Rgba {
    rgb(FAN_AQUA)
}
/// 主强调色 hover：提亮的 Fan Aqua。
pub fn accent_hover() -> Rgba {
    rgb(AQUA_BRIGHT)
}
/// 奶油底上的强调文字：Display Blue 的深色版本。
pub fn accent_text() -> Rgba {
    rgb(BLUE_TEXT)
}
/// 强对比强调填充（开关打开态等）。
pub fn accent_dim() -> Rgba {
    rgb(AQUA_DEEP)
}
/// 警示 / 错误文字与警示条底色：加深的 Vermilion。
pub fn danger() -> Rgba {
    rgb(VERMILION_DEEP)
}
/// 奶油底上的普通输入框底色。
pub fn input_bg() -> Rgba {
    rgb(SILK_LIGHT)
}
/// 输入框内的选区：Fan Aqua 40%。
pub fn selection_bg() -> Rgba {
    rgba(0x62C5BE66)
}
/// 输入光标：Display Blue。
pub fn cursor() -> Rgba {
    rgb(DISPLAY_BLUE)
}
/// 列表选中行：Fan Aqua 25%。
pub fn selected_row() -> Rgba {
    rgba(0x62C5BE40)
}
/// 开关关闭态轨道。
pub fn toggle_off() -> Rgba {
    rgb(SILK_DEEP)
}
/// 滑块轨道：Velvet Ink 18%。
pub fn slider_track() -> Rgba {
    rgba(0x48444B2E)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_keeps_reference_hex_values_in_order() {
        let actual: Vec<(&str, &str)> = ORCA_PALETTE
            .iter()
            .map(|swatch| (swatch.name, swatch.hex))
            .collect();
        assert_eq!(
            actual,
            vec![
                ("Silk Cream", "#EBD9B6"),
                ("Fan Aqua", "#62C5BE"),
                ("Display Blue", "#467EA7"),
                ("Vermilion", "#DD694E"),
                ("Velvet Ink", "#48444B"),
            ]
        );
    }
}
