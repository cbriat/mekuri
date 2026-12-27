//! Preferences ▸ Appearance ▸ App icon: Mekuri's icon is one of six designs of め
//! (assets/app-icon/mekuri/), brush by default. The desktop app shows the choice through
//! [`crate::PdfCraftApp::app_icon_hook`]: in the Dock while it runs, and as the app's icon in Finder.

/// One of the icon designs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppIcon {
    /// A cream brush-written め on indigo, with a small seal reading めくり.
    #[default]
    Brush,
    /// A white め on a vermilion seal stamped on paper.
    Seal,
    /// The rakugo stand's flip card, reading めくり.
    Stand,
    /// A tear-off day calendar (日めくり) whose day is め.
    Calendar,
    /// め with the name beneath.
    Wordmark,
    /// め on a page whose corner turns.
    Page,
}

/// Shows `icon` as the app's icon. `in_finder` is true when the user chose it, so the app's icon in
/// Finder changes too; at start only the Dock needs it.
pub type AppIconHook = Box<dyn FnMut(AppIcon, bool)>;

impl AppIcon {
    pub const ALL: [AppIcon; 6] = [AppIcon::Brush, AppIcon::Seal, AppIcon::Stand, AppIcon::Calendar, AppIcon::Wordmark, AppIcon::Page];

    /// The name in settings and in the automation interface (`app_icon`).
    pub fn id(self) -> &'static str {
        match self {
            AppIcon::Brush => "brush",
            AppIcon::Seal => "seal",
            AppIcon::Stand => "stand",
            AppIcon::Calendar => "calendar",
            AppIcon::Wordmark => "wordmark",
            AppIcon::Page => "page",
        }
    }

    pub fn from_id(id: &str) -> Option<AppIcon> {
        AppIcon::ALL.into_iter().find(|icon| icon.id() == id)
    }

    /// The English name, the translation key.
    pub fn label(self) -> &'static str {
        match self {
            AppIcon::Brush => "Brush",
            AppIcon::Seal => "Seal",
            AppIcon::Stand => "Rakugo stand",
            AppIcon::Calendar => "Day calendar",
            AppIcon::Wordmark => "Name",
            AppIcon::Page => "Page",
        }
    }

    /// A 128 px picture of the design, for Preferences.
    pub fn preview_png(self) -> &'static [u8] {
        match self {
            AppIcon::Brush => include_bytes!("../../../assets/app-icon/mekuri/brush-128.png"),
            AppIcon::Seal => include_bytes!("../../../assets/app-icon/mekuri/seal-128.png"),
            AppIcon::Stand => include_bytes!("../../../assets/app-icon/mekuri/stand-128.png"),
            AppIcon::Calendar => include_bytes!("../../../assets/app-icon/mekuri/calendar-128.png"),
            AppIcon::Wordmark => include_bytes!("../../../assets/app-icon/mekuri/wordmark-128.png"),
            AppIcon::Page => include_bytes!("../../../assets/app-icon/mekuri/page-128.png"),
        }
    }
}

impl crate::PdfCraftApp {
    /// Use `icon` from now on, and show it at once (Preferences, `set_option app_icon`).
    pub fn set_app_icon(&mut self, icon: AppIcon) {
        if icon == self.app_icon {
            return;
        }
        self.app_icon = icon;
        if let Some(show) = self.app_icon_hook.as_mut() {
            show(icon, true);
        }
    }

    /// The chosen icon in the Dock once the window is up; eframe shows the default one at start.
    pub(crate) fn show_app_icon_at_start(&mut self, ctx: &egui::Context) {
        if self.app_icon_shown || ctx.cumulative_frame_nr() < 2 {
            return;
        }
        self.app_icon_shown = true;
        if self.app_icon != AppIcon::default()
            && let Some(show) = self.app_icon_hook.as_mut()
        {
            show(self.app_icon, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AppIcon;

    #[test]
    fn every_icon_has_its_own_name_and_picture() {
        for icon in AppIcon::ALL {
            assert_eq!(AppIcon::from_id(icon.id()), Some(icon));
            assert!(image::load_from_memory(icon.preview_png()).is_ok(), "{} preview decodes", icon.id());
        }
        let ids: std::collections::BTreeSet<_> = AppIcon::ALL.iter().map(|i| i.id()).collect();
        assert_eq!(ids.len(), AppIcon::ALL.len());
        assert_eq!(AppIcon::from_id("lion"), None);
    }
}
