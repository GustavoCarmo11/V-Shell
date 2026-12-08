use std::time::Duration;

use amane::{Animation, Blend, Color, Easing, Service, request_frame};

pub(crate) mod scheme;

// --------------------------------------------------
// THEME MODE
// --------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// Background surfaces composited in the same Wayland layer. Each has its own
/// tint and alpha, independent of the opacity of its foreground controls.
#[derive(Clone, Copy)]
pub enum SurfaceLayer {
    Shell,
    LockField,
    Workspaces,
    StatusIcons,
    TrayIcons,
    LauncherSearch,
    DashboardCard,
    DashboardCalendar,
    DashboardMediaCard,
    CpuTemperature { available: bool },
}

// --------------------------------------------------
// THEME COLORS
// --------------------------------------------------

#[derive(Clone, Copy)]
pub struct ThemeColors {
    pub mode: ThemeMode,

    // Surfaces
    pub bar_surface: Color,
    pub button_surface: Color,
    layer_surface: Color,
    pub workspace_group_surface: Color,
    pub workspace_occupied_surface: Color,
    pub workspace_active_surface: Color,
    pub active_surface: Color,
    pub secondary_container: Color,
    pub on_secondary_container: Color,

    // Active workspace content
    pub active_text: Color,

    // General content
    pub accent: Color,
    pub on_accent: Color,
    pub secondary: Color,
    pub outline: Color,
    pub error: Color,
    pub text: Color,
    pub muted: Color,
    pub divider: Color,
}

// --------------------------------------------------
// THEME SERVICE
// --------------------------------------------------

struct PreviewPalette {
    previous_mode: ThemeMode,
    contents: String,
}

pub struct Theme {
    mode: ThemeMode,
    applied_palette: String,
    preview: Option<PreviewPalette>,

    // Surfaces
    bar_surface: Animation<Color>,
    button_surface: Animation<Color>,
    layer_surface: Animation<Color>,
    workspace_group_surface: Animation<Color>,
    workspace_occupied_surface: Animation<Color>,
    workspace_active_surface: Animation<Color>,
    active_surface: Animation<Color>,
    secondary_container: Animation<Color>,
    on_secondary_container: Animation<Color>,

    // Active workspace
    active_text: Animation<Color>,

    // General content
    accent: Animation<Color>,
    on_accent: Animation<Color>,
    secondary: Animation<Color>,
    outline: Animation<Color>,
    error: Animation<Color>,
    text: Animation<Color>,
    muted: Animation<Color>,
    divider: Animation<Color>,
}

// --------------------------------------------------
// ANIMATION CONFIGURATION
// --------------------------------------------------

const MODE_TRANSITION_DURATION: Duration = crate::material::motion::EFFECTS_DEFAULT;

const WALLPAPER_TRANSITION_DURATION: Duration = crate::material::motion::EFFECTS_SLOW;

fn animated_color(color: Color) -> Animation<Color> {
    Animation::new(color)
        .duration(MODE_TRANSITION_DURATION)
        .easing(Easing::InOut)
}

fn retarget_color(animation: &mut Animation<Color>, target: Color, duration: Duration) {
    let current = animation.value();

    *animation = Animation::new(current)
        .duration(duration)
        .easing(Easing::InOut);

    animation.to(target);
}

// --------------------------------------------------
// THEME COLORS IMPLEMENTATION
// --------------------------------------------------

impl ThemeColors {
    pub fn surface(self, layer: SurfaceLayer) -> Color {
        use crate::material::opacity;

        let (color, alpha) = match layer {
            SurfaceLayer::Shell => (self.bar_surface, opacity::SHELL),
            SurfaceLayer::LockField => (self.layer_surface, opacity::LOCK_FIELD),
            SurfaceLayer::Workspaces | SurfaceLayer::StatusIcons | SurfaceLayer::TrayIcons => {
                (self.layer_surface, opacity::RAIL_GROUPS)
            }
            SurfaceLayer::LauncherSearch => (self.layer_surface, opacity::LAUNCHER_SEARCH),
            SurfaceLayer::DashboardCard => (self.layer_surface, opacity::DASHBOARD_CARD),
            SurfaceLayer::DashboardCalendar => (self.layer_surface, opacity::DASHBOARD_CALENDAR),
            SurfaceLayer::DashboardMediaCard => (self.layer_surface, opacity::DASHBOARD_MEDIA_CARD),
            SurfaceLayer::CpuTemperature { available } => (
                if available {
                    self.secondary_container
                } else {
                    self.workspace_group_surface
                },
                opacity::CPU_TEMPERATURE,
            ),
        };
        Color::rgba(
            color.red(),
            color.green(),
            color.blue(),
            (alpha * 255.0).round() as u8,
        )
    }

    fn from_palette(mode: ThemeMode, contents: &str) -> Self {
        let fallback = Self::fallback(mode);

        // M3 elevation is expressed with tonal surface-container roles in this
        // desktop shell. The merged shell surface itself is rendered in GLSL,
        // so components use these roles instead of layering drop shadows.

        let prefix = match mode {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        };

        let key = |role: &str| format!("{prefix}.{role}");

        let bar_surface = palette_color(
            contents,
            &key("surface_container_lowest"),
            fallback.bar_surface,
            255,
        );
        let text = palette_color(contents, &key("on_surface"), fallback.text, 255);
        let layer = palette_color(
            contents,
            &key("surface_container_high"),
            fallback.layer_surface,
            255,
        );
        let active_surface = palette_color(
            contents,
            &key("primary_container"),
            fallback.active_surface,
            255,
        );

        let mut colors = Self {
            mode,
            bar_surface,

            button_surface: palette_color(
                contents,
                &key("surface_container_low"),
                fallback.button_surface,
                255,
            ),

            layer_surface: distinguish_layer(layer, bar_surface, text),

            // Intermediate surface for controls within a panel.
            workspace_group_surface: palette_color(
                contents,
                &key("surface_container"),
                fallback.workspace_group_surface,
                255,
            ),

            // Use Material 3's strongest surface container role for a clearer
            // distinction between occupied inactive workspaces and the rail.
            workspace_occupied_surface: palette_color(
                contents,
                &key("surface_container_highest"),
                fallback.workspace_occupied_surface,
                255,
            ),

            workspace_active_surface: active_surface,
            active_surface,

            secondary_container: palette_color(
                contents,
                &key("secondary_container"),
                palette_color(
                    contents,
                    &key("surface_container_highest"),
                    fallback.secondary_container,
                    255,
                ),
                255,
            ),

            on_secondary_container: palette_color(
                contents,
                &key("on_secondary_container"),
                palette_color(
                    contents,
                    &key("on_surface"),
                    fallback.on_secondary_container,
                    255,
                ),
                255,
            ),

            active_text: palette_color(
                contents,
                &key("on_primary_container"),
                fallback.active_text,
                255,
            ),

            accent: palette_color(contents, &key("primary"), fallback.accent, 255),
            on_accent: palette_color(contents, &key("on_primary"), fallback.on_accent, 255),
            secondary: palette_color(contents, &key("secondary"), fallback.secondary, 255),
            outline: palette_color(contents, &key("outline"), fallback.outline, 255),
            error: palette_color(contents, &key("error"), fallback.error, 255),

            text,

            muted: palette_color(contents, &key("on_surface_variant"), fallback.muted, 255),

            divider: palette_color(contents, &key("outline_variant"), fallback.divider, 255),
        };
        if mode == ThemeMode::Light {
            colors.boost_workspace_pill_contrast();
        }
        colors
    }

    fn boost_workspace_pill_contrast(&mut self) {
        // Account for both translucent layers over a dark window behind the rail.
        let rail = self.surface(SurfaceLayer::Shell);
        let below_capsule = Color::blend(Color::BLACK, rail, f32::from(rail.alpha()) / 255.0);
        let capsule = self.surface(SurfaceLayer::Workspaces);
        let background = Color::blend(below_capsule, capsule, f32::from(capsule.alpha()) / 255.0);
        let background_tone = surface_tone(background);

        self.workspace_occupied_surface = darken_to_tone(
            self.workspace_occupied_surface,
            self.outline,
            self.text,
            background_tone - 60.0,
        );
        self.workspace_active_surface = darken_to_tone(
            self.workspace_active_surface,
            self.accent,
            self.text,
            (background_tone - 100.0).min(surface_tone(self.workspace_occupied_surface) - 32.0),
        );
    }

    // --------------------------------------------------
    // FALLBACK PALETTES
    // --------------------------------------------------

    fn fallback(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                mode,

                bar_surface: Color::rgba(13, 14, 23, 255),
                button_surface: Color::rgb(49, 50, 68),
                layer_surface: Color::rgb(49, 50, 68),
                workspace_group_surface: Color::rgb(49, 50, 68),
                workspace_occupied_surface: Color::rgb(85, 88, 106),
                workspace_active_surface: Color::rgb(69, 71, 90),
                active_surface: Color::rgb(69, 71, 90),
                secondary_container: Color::rgb(66, 72, 92),
                on_secondary_container: Color::rgb(222, 226, 247),

                active_text: Color::rgb(255, 219, 213),

                accent: Color::rgb(137, 180, 250),
                on_accent: Color::rgb(12, 48, 91),
                secondary: Color::rgb(188, 199, 224),
                outline: Color::rgb(145, 152, 175),
                error: Color::rgb(242, 184, 181),
                text: Color::rgb(205, 214, 244),
                muted: Color::rgb(166, 173, 200),
                divider: Color::rgb(88, 91, 112),
            },

            ThemeMode::Light => Self {
                mode,

                bar_surface: Color::rgba(250, 250, 253, 255),
                button_surface: Color::rgb(220, 224, 232),
                layer_surface: Color::rgb(220, 224, 232),
                workspace_group_surface: Color::rgb(220, 224, 232),
                workspace_occupied_surface: Color::rgb(192, 196, 210),
                workspace_active_surface: Color::rgb(204, 208, 218),
                active_surface: Color::rgb(204, 208, 218),
                secondary_container: Color::rgb(217, 225, 250),
                on_secondary_container: Color::rgb(25, 33, 51),

                active_text: Color::rgb(96, 43, 34),

                accent: Color::rgb(30, 102, 245),
                on_accent: Color::WHITE,
                secondary: Color::rgb(84, 95, 120),
                outline: Color::rgb(114, 117, 138),
                error: Color::rgb(179, 38, 30),
                text: Color::rgb(76, 79, 105),
                muted: Color::rgb(108, 111, 133),
                divider: Color::rgb(172, 176, 190),
            },
        }
    }
}

fn surface_tone(color: Color) -> f32 {
    // The shared layer blends these sRGB channel values before compositing.
    0.2126 * f32::from(color.red())
        + 0.7152 * f32::from(color.green())
        + 0.0722 * f32::from(color.blue())
}

fn darken_to_tone(fill: Color, tint: Color, fallback: Color, limit: f32) -> Color {
    let tone = surface_tone(fill);
    let target = if surface_tone(tint) <= limit {
        tint
    } else {
        fallback
    };
    let target_tone = surface_tone(target);
    if tone > limit && tone > target_tone {
        Color::blend(
            fill,
            target,
            ((tone - limit) / (tone - target_tone)).min(1.0),
        )
    } else {
        fill
    }
}

fn distinguish_layer(layer: Color, shell: Color, on_surface: Color) -> Color {
    use crate::material::opacity;

    // Reserve a visible tonal step even for the most translucent panel card.
    const MIN_COMPOSITED_TONE_GAP: f32 = 18.0;
    let opacity = opacity::DASHBOARD_CARD
        .min(opacity::DASHBOARD_CALENDAR)
        .min(opacity::DASHBOARD_MEDIA_CARD)
        .min(opacity::RAIL_GROUPS);
    let shell_tone = surface_tone(shell);
    let text_delta = surface_tone(on_surface) - shell_tone;
    let gap = (surface_tone(layer) - shell_tone) * text_delta.signum();
    let needed = MIN_COMPOSITED_TONE_GAP / opacity - gap;
    let available = text_delta.abs() - gap;
    if needed > 0.0 && available > 0.0 {
        Color::blend(layer, on_surface, (needed / available).min(1.0))
    } else {
        layer
    }
}

// --------------------------------------------------
// THEME SERVICE METHODS
// --------------------------------------------------

impl Theme {
    // Retorna a paleta atual com valores interpolados.
    pub fn snapshot() -> ThemeColors {
        let theme = Self::read();

        ThemeColors {
            mode: theme.mode,

            bar_surface: theme.bar_surface.value(),
            button_surface: theme.button_surface.value(),
            layer_surface: theme.layer_surface.value(),
            workspace_group_surface: theme.workspace_group_surface.value(),
            workspace_occupied_surface: theme.workspace_occupied_surface.value(),
            workspace_active_surface: theme.workspace_active_surface.value(),
            active_surface: theme.active_surface.value(),
            secondary_container: theme.secondary_container.value(),
            on_secondary_container: theme.on_secondary_container.value(),

            active_text: theme.active_text.value(),

            accent: theme.accent.value(),
            on_accent: theme.on_accent.value(),
            secondary: theme.secondary.value(),
            outline: theme.outline.value(),
            error: theme.error.value(),
            text: theme.text.value(),
            muted: theme.muted.value(),
            divider: theme.divider.value(),
        }
    }

    // Atualiza os destinos de todas as animações.
    fn animate_to(&mut self, colors: ThemeColors, duration: Duration) {
        retarget_color(&mut self.bar_surface, colors.bar_surface, duration);

        retarget_color(&mut self.button_surface, colors.button_surface, duration);
        retarget_color(&mut self.layer_surface, colors.layer_surface, duration);

        retarget_color(
            &mut self.workspace_group_surface,
            colors.workspace_group_surface,
            duration,
        );

        retarget_color(
            &mut self.workspace_occupied_surface,
            colors.workspace_occupied_surface,
            duration,
        );
        retarget_color(
            &mut self.workspace_active_surface,
            colors.workspace_active_surface,
            duration,
        );

        retarget_color(&mut self.active_surface, colors.active_surface, duration);
        retarget_color(
            &mut self.secondary_container,
            colors.secondary_container,
            duration,
        );
        retarget_color(
            &mut self.on_secondary_container,
            colors.on_secondary_container,
            duration,
        );

        retarget_color(&mut self.active_text, colors.active_text, duration);

        retarget_color(&mut self.accent, colors.accent, duration);
        retarget_color(&mut self.on_accent, colors.on_accent, duration);
        retarget_color(&mut self.secondary, colors.secondary, duration);
        retarget_color(&mut self.outline, colors.outline, duration);
        retarget_color(&mut self.error, colors.error, duration);

        retarget_color(&mut self.text, colors.text, duration);

        retarget_color(&mut self.muted, colors.muted, duration);

        retarget_color(&mut self.divider, colors.divider, duration);
    }

    // --------------------------------------------------
    // LIGHT / DARK TOGGLE
    // --------------------------------------------------

    pub fn toggle() {
        let mut theme = Self::write();
        let next_mode = match theme.mode {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
        let contents = theme
            .preview
            .as_ref()
            .map_or(theme.applied_palette.as_str(), |preview| &preview.contents);
        let colors = ThemeColors::from_palette(next_mode, contents);

        theme.mode = next_mode;
        theme.animate_to(colors, MODE_TRANSITION_DURATION);
        if theme.preview.is_none() {
            theme.export_scheme();
        }
        request_frame();
    }

    pub fn show_wallpaper_preview(contents: String) {
        let mut theme = Self::write();
        let previous_mode = theme
            .preview
            .as_ref()
            .map_or(theme.mode, |preview| preview.previous_mode);
        let next_mode = detected_wallpaper_mode(&contents).unwrap_or(theme.mode);
        let colors = ThemeColors::from_palette(next_mode, &contents);

        theme.mode = next_mode;
        theme.preview = Some(PreviewPalette {
            previous_mode,
            contents,
        });
        theme.animate_to(colors, WALLPAPER_TRANSITION_DURATION);
    }

    pub fn finish_wallpaper_preview(confirmed: bool) {
        if Self::read().preview.is_none() {
            return;
        }
        let mut theme = Self::write();
        let Some(preview) = theme.preview.take() else {
            return;
        };
        if confirmed {
            theme.applied_palette = preview.contents;
            theme.export_scheme();
        } else {
            let colors = ThemeColors::from_palette(preview.previous_mode, &theme.applied_palette);
            theme.mode = preview.previous_mode;
            theme.animate_to(colors, WALLPAPER_TRANSITION_DURATION);
        }
    }

    pub fn refresh_applied_palette(contents: String) {
        let mut theme = Self::write();
        if theme.preview.is_none() {
            let colors = ThemeColors::from_palette(theme.mode, &contents);
            theme.animate_to(colors, WALLPAPER_TRANSITION_DURATION);
        }
        theme.applied_palette = contents;
        theme.export_scheme();
    }

    pub fn export_scheme(&self) {
        let mode = self
            .preview
            .as_ref()
            .map_or(self.mode, |preview| preview.previous_mode);
        if let Err(error) = scheme::publish(mode, &self.applied_palette) {
            eprintln!("V-Shell: erro ao exportar o esquema de cores: {error}");
        }
    }
}

// --------------------------------------------------
// SERVICE INITIALIZATION
// --------------------------------------------------

impl Service for Theme {
    fn new() -> Self {
        let applied_palette = crate::wallpaper::applied_palette();
        let mode = detected_wallpaper_mode(&applied_palette).unwrap_or(ThemeMode::Dark);
        let colors = ThemeColors::from_palette(mode, &applied_palette);

        Self {
            mode,
            applied_palette,
            preview: None,

            bar_surface: animated_color(colors.bar_surface),
            button_surface: animated_color(colors.button_surface),
            layer_surface: animated_color(colors.layer_surface),
            workspace_group_surface: animated_color(colors.workspace_group_surface),
            workspace_occupied_surface: animated_color(colors.workspace_occupied_surface),
            workspace_active_surface: animated_color(colors.workspace_active_surface),
            active_surface: animated_color(colors.active_surface),
            secondary_container: animated_color(colors.secondary_container),
            on_secondary_container: animated_color(colors.on_secondary_container),

            active_text: animated_color(colors.active_text),

            accent: animated_color(colors.accent),
            on_accent: animated_color(colors.on_accent),
            secondary: animated_color(colors.secondary),
            outline: animated_color(colors.outline),
            error: animated_color(colors.error),
            text: animated_color(colors.text),
            muted: animated_color(colors.muted),
            divider: animated_color(colors.divider),
        }
    }

    fn listen() {}
}

// --------------------------------------------------
// PALETTE FILE
// --------------------------------------------------

fn detected_wallpaper_mode(contents: &str) -> Option<ThemeMode> {
    contents.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;

        if key.trim() != "suggested_mode" {
            return None;
        }

        match value.trim() {
            "light" => Some(ThemeMode::Light),
            "dark" => Some(ThemeMode::Dark),
            _ => None,
        }
    })
}

// --------------------------------------------------
// COLOR PARSING
// --------------------------------------------------

fn palette_color(contents: &str, key: &str, fallback: Color, alpha: u8) -> Color {
    palette_entry(contents, key, alpha).unwrap_or(fallback)
}

fn palette_entry(contents: &str, key: &str, alpha: u8) -> Option<Color> {
    contents.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;

        if name.trim() == key {
            parse_hex(value.trim(), alpha)
        } else {
            None
        }
    })
}

fn parse_hex(value: &str, alpha: u8) -> Option<Color> {
    let hex = value.strip_prefix('#').unwrap_or(value);

    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }

    let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;

    Some(Color::rgba(red, green, blue, alpha))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_color_follows_the_wallpaper_palette_in_both_modes() {
        let palette = "dark.secondary=#bfc7df\nlight.secondary=#535e77";
        for (mode, expected) in [
            (ThemeMode::Dark, Color::rgb(191, 199, 223)),
            (ThemeMode::Light, Color::rgb(83, 94, 119)),
        ] {
            assert_eq!(ThemeColors::from_palette(mode, palette).secondary, expected);
            assert_eq!(
                ThemeColors::from_palette(mode, "").secondary,
                ThemeColors::fallback(mode).secondary,
            );
        }
    }

    #[test]
    fn light_workspace_pills_keep_distinct_tones_on_a_pale_capsule() {
        let palette = "light.surface_container_lowest=#ffffff\n\
            light.surface_container_high=#f1f1f1\n\
            light.surface_container_highest=#e6e6e6\n\
            light.primary_container=#e9e9e9\n\
            light.primary=#606060\n\
            light.outline=#848484\n\
            light.on_surface=#202020";
        let theme = ThemeColors::from_palette(ThemeMode::Light, palette);
        let capsule = theme.surface(SurfaceLayer::Workspaces);
        let rail = theme.surface(SurfaceLayer::Shell);
        let background = Color::blend(
            Color::blend(Color::BLACK, rail, f32::from(rail.alpha()) / 255.0),
            capsule,
            f32::from(capsule.alpha()) / 255.0,
        );
        let occupied = surface_tone(theme.workspace_occupied_surface);
        let active = surface_tone(theme.workspace_active_surface);
        assert!(surface_tone(background) - occupied >= 59.0);
        assert!(surface_tone(background) - active >= 99.0);
        assert!(occupied - active >= 31.0);
        assert_eq!(theme.active_surface, Color::rgb(233, 233, 233));
    }

    #[test]
    fn translucent_layers_keep_a_tonal_step_for_low_contrast_palettes() {
        let palette = "dark.surface_container_lowest=#171519\n\
            dark.surface_container_high=#19171d\n\
            dark.on_surface=#e8e0eb\n\
            light.surface_container_lowest=#faf8fc\n\
            light.surface_container_high=#f8f6fa\n\
            light.on_surface=#211d23";

        for (mode, direction) in [(ThemeMode::Dark, 1.0), (ThemeMode::Light, -1.0)] {
            let theme = ThemeColors::from_palette(mode, palette);
            for layer in [
                SurfaceLayer::Workspaces,
                SurfaceLayer::StatusIcons,
                SurfaceLayer::TrayIcons,
                SurfaceLayer::LauncherSearch,
                SurfaceLayer::DashboardCard,
                SurfaceLayer::DashboardCalendar,
                SurfaceLayer::DashboardMediaCard,
            ] {
                let fill = theme.surface(layer);
                let shell_tone = surface_tone(theme.bar_surface);
                let gap = (surface_tone(fill) - shell_tone) * f32::from(fill.alpha()) / 255.0;
                assert!(gap * direction >= 17.5, "{mode:?} layer gap: {gap}");
            }
        }
    }

    #[test]
    fn layers_with_enough_separation_keep_their_material_tone() {
        let layer = Color::rgb(68, 59, 52);
        assert_eq!(
            distinguish_layer(layer, Color::rgb(15, 15, 15), Color::WHITE),
            layer
        );
    }
}
