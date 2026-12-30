//! Match dropdowns to their value column, even when a selection is longer
//! than its neighbours. egui treats ComboBox::width as a minimum, and
//! truncates against the surrounding UI, not against that minimum.
use egui::{Align, AsIdSalt, ComboBox, InnerResponse, Layout, Ui, WidgetText, vec2};

/// Align the starts of the fields as well as their right edges.
pub(crate) fn label(ui: &mut Ui, width: f32, text: &str) -> egui::Response {
    ui.add_sized([width, ui.spacing().interact_size.y], egui::Label::new(text).halign(Align::Min).truncate()).on_hover_text(text)
}

/// The only field left in this row. Its parent already bounds the text.
pub(crate) fn field(ui: &Ui, salt: impl AsIdSalt) -> ComboBox {
    ComboBox::from_id_salt(salt).width(ui.available_width().max(ui.spacing().interact_size.y)).truncate()
}

/// An explicit column in a grid, or a field with buttons beside it.
/// The cell may not have a measured size yet on the first pass.
pub(crate) fn sized(ui: &Ui, salt: impl AsIdSalt, width: f32) -> Column {
    let width = width.max(ui.spacing().interact_size.y);
    Column { combo: ComboBox::from_id_salt(salt).width(width).truncate(), width }
}

pub(crate) struct Column {
    combo: ComboBox,
    width: f32,
}

impl Column {
    pub(crate) fn selected_text(mut self, text: impl Into<WidgetText>) -> Self {
        self.combo = self.combo.selected_text(text);
        self
    }

    pub(crate) fn height(mut self, height: f32) -> Self {
        self.combo = self.combo.height(height);
        self
    }

    pub(crate) fn show_ui<R>(self, ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<Option<R>> {
        let size = vec2(self.width, ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| self.combo.show_ui(ui, contents)).inner
    }
}
