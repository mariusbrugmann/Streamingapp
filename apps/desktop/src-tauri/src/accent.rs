//! The accent colour of Windows. Light and dark the page learns from the web view.

use windows::{
    Foundation::TypedEventHandler,
    UI::ViewManagement::{UIColorType, UISettings},
};

/// Tells of changes for as long as it exists.
pub struct Accent(UISettings);

impl Accent {
    /// `None` where Windows does not say.
    pub fn new() -> Option<Self> {
        UISettings::new().ok().map(Self)
    }

    /// As `#rrggbb`.
    pub fn colour(&self) -> Option<String> {
        let colour = self.0.GetColorValue(UIColorType::Accent).ok()?;
        Some(format!("#{:02x}{:02x}{:02x}", colour.R, colour.G, colour.B))
    }

    /// Windows calls this on a thread of its own, also when only light and dark change.
    pub fn on_change(&self, tell: impl Fn(String) + Send + Sync + 'static) {
        let handler = TypedEventHandler::new(move |settings: windows::core::Ref<UISettings>, _| {
            if let Some(colour) = settings.cloned().and_then(|now| Self(now).colour()) {
                tell(colour);
            }
            Ok(())
        });
        // Without this the colour is right again after the next start.
        let _ = self.0.ColorValuesChanged(&handler);
    }
}
