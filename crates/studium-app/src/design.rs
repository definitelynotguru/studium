//! Shared native design vocabulary: layout presets, resolved appearance roles and metrics.

use rune::tok::TextStyle;
use rune::{Color, Family};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub(crate) enum LayoutPreset {
    #[default]
    Marginalia,
    Register,
    Fieldwork,
}

impl LayoutPreset {
    pub(crate) const ALL: [LayoutPreset; 3] = [
        LayoutPreset::Marginalia,
        LayoutPreset::Register,
        LayoutPreset::Fieldwork,
    ];

    pub(crate) fn from_pref(value: &str) -> Option<Self> {
        match value {
            "marginalia" => Some(Self::Marginalia),
            "register" => Some(Self::Register),
            "fieldwork" => Some(Self::Fieldwork),
            _ => None,
        }
    }

    pub(crate) fn as_pref(self) -> &'static str {
        match self {
            Self::Marginalia => "marginalia",
            Self::Register => "register",
            Self::Fieldwork => "fieldwork",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Marginalia => "Marginalia",
            Self::Register => "Register",
            Self::Fieldwork => "Fieldwork",
        }
    }

    pub(crate) fn sans_family(self) -> &'static str {
        match self {
            Self::Marginalia => "Source Sans 3",
            Self::Register => "IBM Plex Sans",
            Self::Fieldwork => "Archivo",
        }
    }

    pub(crate) fn title_family(self) -> &'static str {
        match self {
            Self::Marginalia => "Newsreader",
            Self::Register => "IBM Plex Sans",
            Self::Fieldwork => "Archivo",
        }
    }

    pub(crate) fn base_row_height(self) -> f32 {
        match self {
            Self::Marginalia => 31.0,
            Self::Register => 27.0,
            Self::Fieldwork => 29.0,
        }
    }

    pub(crate) fn nav_width(self) -> f32 {
        match self {
            Self::Marginalia => 208.0,
            Self::Register => 170.0,
            Self::Fieldwork => 0.0,
        }
    }

    pub(crate) fn inspector_width(self) -> f32 {
        match self {
            Self::Marginalia => 304.0,
            Self::Register => 304.0,
            Self::Fieldwork => 328.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Palette {
    pub ground: Color,
    pub quiet: Color,
    pub inset: Color,
    pub ink: Color,
    pub supporting: Color,
    pub muted: Color,
    pub rule: Color,
    pub strong_rule: Color,
    pub action: Color,
    pub on_action: Color,
    pub selected: Color,
    pub lead: Color,
    pub focus: Color,
    pub desk: Color,
    pub error: Color,
    pub success: Color,
    pub graph_source: Color,
    pub graph_author: Color,
    pub graph_topic: Color,
    pub graph_external: Color,
    pub shadow: Color,
    pub overlay: Color,
}

fn rgb(hex: u32) -> Color {
    Color::srgb(hex)
}

impl Palette {
    fn marginalia(dark: bool) -> Self {
        if dark {
            Self {
                ground: rgb(0x191714),
                quiet: rgb(0x201E1A),
                inset: rgb(0x26231F),
                ink: rgb(0xECE7DC),
                supporting: rgb(0xCFC8BA),
                muted: rgb(0xA69E90),
                rule: rgb(0x332F29),
                strong_rule: rgb(0x4D473D),
                action: rgb(0x8C2433),
                on_action: rgb(0xFFF7F2),
                selected: rgb(0x2F2324),
                lead: rgb(0xE39AA3),
                focus: rgb(0xF0B6BD),
                desk: rgb(0x13110F),
                error: rgb(0xFFA59E),
                success: rgb(0x95D2AE),
                graph_source: rgb(0xE39AA3),
                graph_author: rgb(0x8FC5D6),
                graph_topic: rgb(0xA3CDAF),
                graph_external: rgb(0xD2C1A9),
                shadow: Color::srgba(0x000000A8),
                overlay: Color::srgba(0x0B0907A6),
            }
        } else {
            Self {
                ground: rgb(0xF4F2ED),
                quiet: rgb(0xFAF9F5),
                inset: rgb(0xEEEBE4),
                ink: rgb(0x1B1A17),
                supporting: rgb(0x3D3A34),
                muted: rgb(0x69635A),
                rule: rgb(0xDCD7CC),
                strong_rule: rgb(0xB6AFA1),
                action: rgb(0x6F1D2B),
                on_action: rgb(0xFDF9F3),
                selected: rgb(0xEFE4DF),
                lead: rgb(0x6F1D2B),
                focus: rgb(0x6F1D2B),
                desk: rgb(0xEAE7E0),
                error: rgb(0x9E2325),
                success: rgb(0x205E43),
                graph_source: rgb(0x6F1D2B),
                graph_author: rgb(0x28596B),
                graph_topic: rgb(0x345E46),
                graph_external: rgb(0x62574A),
                shadow: Color::srgba(0x1B1A1738),
                overlay: Color::srgba(0x1B1A1766),
            }
        }
    }

    fn register(dark: bool) -> Self {
        if dark {
            Self {
                ground: rgb(0x10161B),
                quiet: rgb(0x151C22),
                inset: rgb(0x1B232B),
                ink: rgb(0xE7EEF2),
                supporting: rgb(0xC2CED6),
                muted: rgb(0x92A0AA),
                rule: rgb(0x25313A),
                strong_rule: rgb(0x3C4A55),
                action: rgb(0x0F6C75),
                on_action: rgb(0xF7FCFC),
                selected: rgb(0x163238),
                lead: rgb(0x5BC8CE),
                focus: rgb(0x7AD7DC),
                desk: rgb(0x0A1014),
                error: rgb(0xFFA59E),
                success: rgb(0x95D2AE),
                graph_source: rgb(0x5BC8CE),
                graph_author: rgb(0xC3A8E0),
                graph_topic: rgb(0x9AC2A5),
                graph_external: rgb(0xD2C1A9),
                shadow: Color::srgba(0x000000A8),
                overlay: Color::srgba(0x060A0EA6),
            }
        } else {
            Self {
                ground: rgb(0xEDF0F3),
                quiet: rgb(0xF5F7F9),
                inset: rgb(0xE4E9ED),
                ink: rgb(0x151B20),
                supporting: rgb(0x39454D),
                muted: rgb(0x66737C),
                rule: rgb(0xD2DAE0),
                strong_rule: rgb(0xA9B6BF),
                action: rgb(0x0B666E),
                on_action: rgb(0xF7FCFC),
                selected: rgb(0xD9EAEC),
                lead: rgb(0x0B666E),
                focus: rgb(0x0B666E),
                desk: rgb(0xE3E7EA),
                error: rgb(0x9E2325),
                success: rgb(0x205E43),
                graph_source: rgb(0x0B666E),
                graph_author: rgb(0x6A4B8C),
                graph_topic: rgb(0x345E46),
                graph_external: rgb(0x62574A),
                shadow: Color::srgba(0x10161B38),
                overlay: Color::srgba(0x10161B66),
            }
        }
    }

    fn fieldwork(dark: bool) -> Self {
        if dark {
            Self {
                ground: rgb(0x121713),
                quiet: rgb(0x181E1A),
                inset: rgb(0x1E2621),
                ink: rgb(0xE8EDE7),
                supporting: rgb(0xC4D0C6),
                muted: rgb(0x95A39A),
                rule: rgb(0x28322B),
                strong_rule: rgb(0x405046),
                action: rgb(0x4F7C61),
                on_action: rgb(0xF8FBF8),
                selected: rgb(0x1D3025),
                lead: rgb(0x9AC2A5),
                focus: rgb(0xA9D5B7),
                desk: rgb(0x0D110E),
                error: rgb(0xFFA59E),
                success: rgb(0x95D2AE),
                graph_source: rgb(0x9AC2A5),
                graph_author: rgb(0x8FC5D6),
                graph_topic: rgb(0xD7B985),
                graph_external: rgb(0xD2C1A9),
                shadow: Color::srgba(0x000000A8),
                overlay: Color::srgba(0x070B08A6),
            }
        } else {
            Self {
                ground: rgb(0xF0F1EC),
                quiet: rgb(0xF6F7F3),
                inset: rgb(0xE5E8DF),
                ink: rgb(0x171C18),
                supporting: rgb(0x3A453D),
                muted: rgb(0x667269),
                rule: rgb(0xD8DDD3),
                strong_rule: rgb(0xB3BCAE),
                action: rgb(0x3D5F4B),
                on_action: rgb(0xF8FBF8),
                selected: rgb(0xDCE8DD),
                lead: rgb(0x3D5F4B),
                focus: rgb(0x3D5F4B),
                desk: rgb(0xE2E4DA),
                error: rgb(0x9E2325),
                success: rgb(0x205E43),
                graph_source: rgb(0x3D5F4B),
                graph_author: rgb(0x28596B),
                graph_topic: rgb(0x7A5A2E),
                graph_external: rgb(0x62574A),
                shadow: Color::srgba(0x12171338),
                overlay: Color::srgba(0x12171366),
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Design {
    pub preset: LayoutPreset,
    pub dark: bool,
    pub text_scale: f32,
    pub palette: Palette,
}

impl Design {
    pub(crate) fn resolve(preset: LayoutPreset, dark: bool, system_text_scale: f32) -> Self {
        let text_scale = system_text_scale.clamp(0.8, 2.0);
        let palette = match preset {
            LayoutPreset::Marginalia => Palette::marginalia(dark),
            LayoutPreset::Register => Palette::register(dark),
            LayoutPreset::Fieldwork => Palette::fieldwork(dark),
        };
        Self {
            preset,
            dark,
            text_scale,
            palette,
        }
    }

    pub(crate) fn theme(&self) -> rune::tok::Theme {
        let p = self.palette;
        rune::tok::Theme {
            bg: p.ground,
            card: p.quiet,
            card_border: p.rule,
            text: p.ink,
            text_secondary: p.supporting,
            separator: p.rule,
            control_track: p.inset,
            control_off: p.inset,
            indicator: p.lead,
            knob: p.on_action,
            hover: p.quiet,
            press: p.selected,
            shadow: p.shadow,
            shadow_soft: p.shadow,
            edge: p.strong_rule,
            knob_shadow: p.shadow,
        }
    }

    pub(crate) fn for_test(preset: LayoutPreset, dark: bool) -> Self {
        Self {
            preset,
            dark,
            text_scale: 1.0,
            palette: match preset {
                LayoutPreset::Marginalia => Palette::marginalia(dark),
                LayoutPreset::Register => Palette::register(dark),
                LayoutPreset::Fieldwork => Palette::fieldwork(dark),
            },
        }
    }

    pub(crate) fn scaled(&self, value: f32) -> f32 {
        value * self.text_scale
    }

    pub(crate) fn row_height(&self) -> f32 {
        self.preset.base_row_height() + (self.text_scale - 1.0).max(0.0) * 18.0
    }

    pub(crate) fn control_height(&self) -> f32 {
        28.0_f32.max(self.scaled(18.0) + 10.0)
    }

    pub(crate) fn nav_width(&self, viewport_width: f32) -> f32 {
        let base = self.preset.nav_width();
        if base <= 0.0 {
            return 0.0;
        }
        let scaled = base + (self.text_scale - 1.0).max(0.0) * 100.0;
        if viewport_width < 820.0 {
            (scaled * 0.86).min(viewport_width * 0.27)
        } else {
            scaled
        }
    }

    pub(crate) fn inspector_width(&self, viewport_width: f32) -> f32 {
        let base = self.preset.inspector_width();
        let scaled = base + (self.text_scale - 1.0).max(0.0) * 48.0;
        scaled.min((viewport_width * 0.34).max(240.0))
    }

    pub(crate) fn ledger_height(&self) -> f32 {
        190.0 + (self.text_scale - 1.0).max(0.0) * 140.0
    }

    pub(crate) fn reader_rail_width(&self) -> f32 {
        match self.preset {
            LayoutPreset::Marginalia => 224.0,
            LayoutPreset::Register => 196.0,
            LayoutPreset::Fieldwork => 244.0,
        }
    }

    pub(crate) fn reader_dock_height(&self) -> f32 {
        166.0_f32.max(self.scaled(18.0) * 4.0 + 84.0)
    }

    pub(crate) fn gap(&self, value: f32) -> f32 {
        value.max(self.text_scale * 4.0)
    }

    pub(crate) fn style(
        &self,
        size: f32,
        weight: f32,
        line_height: f32,
        family: &'static str,
    ) -> TextStyle {
        TextStyle::new(self.scaled(size), weight)
            .family(Family::Named(family))
            .lh(self.scaled(line_height))
    }

    pub(crate) fn body(&self) -> TextStyle {
        self.style(13.0, 400.0, 18.0, self.preset.sans_family())
    }

    pub(crate) fn label(&self) -> TextStyle {
        self.style(13.0, 600.0, 18.0, self.preset.sans_family())
    }

    pub(crate) fn supporting_label(&self) -> TextStyle {
        self.style(13.0, 400.0, 18.0, self.preset.sans_family())
    }

    pub(crate) fn caption(&self) -> TextStyle {
        self.style(12.0, 400.0, 16.0, self.preset.sans_family())
    }

    pub(crate) fn numeric(&self) -> TextStyle {
        self.style(12.0, 500.0, 16.0, self.preset.sans_family())
            .features("'tnum' 1")
    }

    pub(crate) fn row_title(&self) -> TextStyle {
        match self.preset {
            LayoutPreset::Marginalia => self.style(15.0, 500.0, 20.0, self.preset.title_family()),
            LayoutPreset::Register => self.style(13.0, 500.0, 18.0, self.preset.title_family()),
            LayoutPreset::Fieldwork => self.style(13.5, 600.0, 18.0, self.preset.title_family()),
        }
    }

    pub(crate) fn selected_title(&self) -> TextStyle {
        self.style(20.0, 500.0, 24.0, self.preset.title_family())
    }

    pub(crate) fn question(&self) -> TextStyle {
        self.style(24.0, 500.0, 29.0, self.preset.title_family())
    }

    pub(crate) fn heading(&self) -> TextStyle {
        self.style(15.0, 600.0, 20.0, self.preset.sans_family())
    }

    pub(crate) fn section_label(&self) -> TextStyle {
        self.style(11.0, 600.0, 16.0, self.preset.sans_family())
            .tracking(0.4)
    }
}
