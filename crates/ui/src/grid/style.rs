use egui::Color32;

/// Colours for the dark theme, the only one the application has.
#[derive(Clone, Debug, PartialEq)]
pub struct GridStyle {
    pub measure: Color32,
    pub measure_active: Color32,
    pub main_beat: Color32,
    pub straight: Color32,
    pub triplet: Color32,
    pub ghost: Color32,
}

impl Default for GridStyle {
    fn default() -> Self {
        Self {
            measure: Color32::from_rgb(222, 226, 238),
            measure_active: Color32::from_rgb(255, 255, 255),
            main_beat: Color32::from_rgba_premultiplied(122, 127, 142, 96),
            straight: Color32::from_rgba_premultiplied(63, 75, 95, 48),
            triplet: Color32::from_rgba_premultiplied(126, 84, 44, 64),
            ghost: Color32::from_rgb(255, 205, 90),
        }
    }
}
