//! The font the desktop uses for its interface.
//!
//! The theme's default family is `.SystemUIFont`, which GPUI maps to the system font on macOS
//! (San Francisco) and on Windows (the message font, Segoe UI). On Linux GPUI maps it to a fixed
//! family instead, so the desktop's own setting is read here, through the XDG settings portal.
//!
//! The family goes into the theme. The theme's size stays GPUI Kit's, which its spacing is made
//! for; the system's size goes to the controls of the GNOME skin alone.

use std::{env, time::Duration};

use futures_lite::{FutureExt as _, StreamExt as _, stream};
use gpui::{App, AsyncApp, Global, Pixels, SharedString, px};

/// Forces a font family, e.g. `Noto Sans`, to try another font without changing the system.
const OVERRIDE_ENV: &str = "GPUI_KIT_RSX_APP_FONT";

/// The family GPUI resolves by itself, used when the system names none that is installed.
const DEFAULT_FAMILY: &str = ".SystemUIFont";

/// How long to wait for the system at startup. The window opens afterwards, so keep it short.
const READ_TIMEOUT: Duration = Duration::from_millis(200);

/// A desktop gives sizes in points, of which 72 make an inch of 96 pixels.
const PIXELS_PER_POINT: f32 = 96. / 72.;

/// The words that may follow the family in a GNOME (Pango) font description, in lower case.
const STYLE_WORDS: &[&str] = &[
    "thin",
    "ultra-light",
    "extra-light",
    "light",
    "semi-light",
    "demi-light",
    "book",
    "regular",
    "medium",
    "semi-bold",
    "demi-bold",
    "bold",
    "ultra-bold",
    "extra-bold",
    "heavy",
    "black",
    "ultra-black",
    "extra-black",
    "normal",
    "roman",
    "italic",
    "oblique",
    "small-caps",
    "ultra-condensed",
    "extra-condensed",
    "condensed",
    "semi-condensed",
    "semi-expanded",
    "expanded",
    "extra-expanded",
    "ultra-expanded",
];

/// What a desktop's font setting says.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Description {
    /// The families the value may stand for, the most likely first.
    families: Vec<String>,
    size: Option<Pixels>,
}

/// Where a desktop keeps its UI font, and how it writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// GNOME, and the desktops built on its settings: `Ubuntu Sans Bold 10`.
    Gnome,
    /// KDE Plasma: `Noto Sans,10,-1,5,50,0,0,0,0,0`.
    Kde,
}

impl Source {
    /// The order to ask in. KDE may also answer for GNOME's key, with a default that is not
    /// the user's choice, so on KDE its own key comes first.
    fn in_order(desktop: &str) -> [Self; 2] {
        if desktop.split(':').any(|name| name == "KDE") {
            [Self::Kde, Self::Gnome]
        } else {
            [Self::Gnome, Self::Kde]
        }
    }

    /// The namespace and the key in the settings portal.
    fn setting(self) -> (&'static str, &'static str) {
        match self {
            Self::Gnome => ("org.gnome.desktop.interface", "font-name"),
            Self::Kde => ("org.kde.kdeglobals.General", "font"),
        }
    }

    fn describe(self, value: &str) -> Description {
        match self {
            Self::Gnome => gnome(value),
            Self::Kde => kde(value),
        }
    }
}

/// A size in points as pixels, if it is a size at all.
fn points(text: &str) -> Option<Pixels> {
    let value = text.parse::<f32>().ok().filter(|value| *value > 0.)?;
    Some(px(value * PIXELS_PER_POINT))
}

/// A Pango description is `family [style words] [size]`, the size in points or, with `px`, in
/// pixels. A family may itself end in a style word ("Arial Black"), so every reading is
/// returned, the longest family first, for the caller to take the first one that is installed.
fn gnome(value: &str) -> Description {
    // Variations such as `@wght=500` follow the size.
    let mut words: Vec<&str> = value
        .split_whitespace()
        .filter(|word| !word.starts_with('@'))
        .collect();
    let size = words.last().and_then(|word| match word.strip_suffix("px") {
        Some(pixels) => pixels.parse::<f32>().ok().map(px),
        None => points(word),
    });
    if size.is_some() {
        words.pop();
    }

    let mut families = Vec::new();
    while !words.is_empty() {
        families.push(words.join(" ").trim_end_matches(',').to_owned());
        let ends_in_style = words.last().is_some_and(|word| {
            STYLE_WORDS.contains(&word.trim_end_matches(',').to_ascii_lowercase().as_str())
        });
        if !ends_in_style {
            break;
        }
        words.pop();
    }
    Description { families, size }
}

/// KDE writes the family first, then the size in points (-1 when it is set in pixels, which
/// come next).
fn kde(value: &str) -> Description {
    let mut fields = value.split(',').map(str::trim);
    let families = fields
        .next()
        .filter(|family| !family.is_empty())
        .map(str::to_owned)
        .into_iter()
        .collect();
    let in_points = fields.next().and_then(points);
    let in_pixels = fields
        .next()
        .and_then(|text| text.parse::<f32>().ok())
        .filter(|value| *value > 0.)
        .map(px);
    Description {
        families,
        size: in_points.or(in_pixels),
    }
}

/// The first candidate that is installed.
fn first_installed<'a>(candidates: &'a [String], installed: &[String]) -> Option<&'a String> {
    candidates
        .iter()
        .find(|candidate| installed.contains(candidate))
}

/// The installed family the system asked for.
#[derive(Default)]
struct SystemFont(Option<SharedString>);

impl Global for SystemFont {}

/// The family the theme should use.
pub(crate) fn family(cx: &App) -> SharedString {
    cx.try_global::<SystemFont>()
        .and_then(|font| font.0.clone())
        .unwrap_or_else(|| DEFAULT_FAMILY.into())
}

/// Stores the first installed family of `font` and gives the controls its size. Returns
/// whether [`family`] changed.
pub(crate) fn set(cx: &mut App, font: &Description) -> bool {
    gpui_kit_native_skin::set_adwaita_text_size(cx, font.size);
    let candidates = &font.families;
    let installed = if candidates.is_empty() {
        Vec::new()
    } else {
        cx.text_system().all_font_names()
    };
    let found = first_installed(candidates, &installed)
        .cloned()
        .map(SharedString::from);
    let before = family(cx);
    cx.set_global(SystemFont(found));
    family(cx) != before
}

/// Stores a family as if the system had it installed: the test platform has no fonts.
#[cfg(test)]
pub(crate) fn set_installed(cx: &mut App, family: &'static str) {
    cx.set_global(SystemFont(Some(family.into())));
}

/// The family forced through [`OVERRIDE_ENV`].
fn forced() -> Option<String> {
    env::var(OVERRIDE_ENV)
        .ok()
        .map(|family| family.trim().to_owned())
        .filter(|family| !family.is_empty())
}

fn sources() -> [Source; 2] {
    Source::in_order(&env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
}

/// The first source that has a value, with that value.
async fn first_setting() -> Option<(Source, String)> {
    for source in sources() {
        let (namespace, key) = source.setting();
        if let Some(value) = portal::read(namespace, key).await {
            return Some((source, value));
        }
    }
    None
}

/// Reads the font the system asks for, to pass to [`set`]. Empty when GPUI's own choice is
/// right (macOS, Windows) or the system does not answer in time.
pub(crate) async fn read(cx: &mut AsyncApp) -> Description {
    if let Some(family) = forced() {
        return Description {
            families: vec![family],
            size: None,
        };
    }
    let timer = cx.background_executor().timer(READ_TIMEOUT);
    let timeout = async {
        timer.await;
        None
    };
    first_setting()
        .or(timeout)
        .await
        .map_or_default(|(source, value)| source.describe(&value))
}

/// A setting's value now, if it has one, followed by the values it takes later.
fn current_then(current: Option<String>, changes: stream::Boxed<String>) -> stream::Boxed<String> {
    stream::iter(current).chain(changes).boxed()
}

/// Follows the font in the system settings, passes its size to the controls, and calls
/// `on_change` whenever the family to use changes. That includes the first value: [`read`] may have given up before it arrived.
pub(crate) fn watch(cx: &mut App, on_change: impl Fn(&mut App) + 'static) {
    if forced().is_some() {
        return;
    }
    cx.spawn(async move |cx| {
        let Some((source, _)) = first_setting().await else {
            return;
        };
        let (namespace, key) = source.setting();
        // Subscribe before reading, so that no change gets lost between the two.
        let Some(changes) = portal::changes(namespace, key).await else {
            return;
        };
        let mut values = current_then(portal::read(namespace, key).await, changes);
        while let Some(value) = values.next().await {
            let font = source.describe(&value);
            cx.update(|cx| {
                if set(cx, &font) {
                    on_change(cx);
                }
            });
        }
    })
    .detach();
}

/// The XDG settings portal. This is the only code that exists on Linux alone: `ashpd` is a
/// Linux dependency.
#[cfg(target_os = "linux")]
mod portal {
    use ashpd::desktop::settings::Settings;
    use futures_lite::{StreamExt as _, stream};

    /// A setting's text value, or `None` when there is no portal or no such setting.
    pub(super) async fn read(namespace: &str, key: &str) -> Option<String> {
        let settings = Settings::new().await.ok()?;
        settings.read::<String>(namespace, key).await.ok()
    }

    /// The values a setting takes from now on.
    pub(super) async fn changes(namespace: &str, key: &str) -> Option<stream::Boxed<String>> {
        let settings = Settings::new().await.ok()?;
        let values = settings
            .receive_setting_changed_with_args::<String>(namespace, key)
            .await
            .ok()?;
        Some(values.filter_map(Result::ok).boxed())
    }
}

/// Other systems have no portal, and GPUI already picks their UI font.
#[cfg(not(target_os = "linux"))]
mod portal {
    use futures_lite::stream;

    pub(super) async fn read(_namespace: &str, _key: &str) -> Option<String> {
        std::future::ready(None).await
    }

    pub(super) async fn changes(_namespace: &str, _key: &str) -> Option<stream::Boxed<String>> {
        std::future::ready(None).await
    }
}

#[cfg(test)]
mod tests {
    use futures_lite::{StreamExt as _, future, stream};

    use gpui::px;

    use super::{Description, Source, current_then, first_installed, gnome, kde};

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    fn font(families: &[&str], size: Option<f32>) -> Description {
        Description {
            families: names(families),
            size: size.map(px),
        }
    }

    #[test]
    fn reads_a_gnome_font() {
        assert_eq!(gnome("Ubuntu Sans 12"), font(&["Ubuntu Sans"], Some(16.)));
        assert_eq!(gnome("Cantarell, 12"), font(&["Cantarell"], Some(16.)));
        assert_eq!(gnome("Open Sans 10.5"), font(&["Open Sans"], Some(14.)));
        assert_eq!(gnome("Inter 14px @wght=500"), font(&["Inter"], Some(14.)));
        assert_eq!(gnome("Cantarell"), font(&["Cantarell"], None));
        assert_eq!(gnome(""), font(&[], None));
    }

    #[test]
    fn offers_every_reading_of_trailing_style_words() {
        assert_eq!(
            gnome("Noto Sans Bold Italic 12").families,
            names(&["Noto Sans Bold Italic", "Noto Sans Bold", "Noto Sans"])
        );
        assert_eq!(
            gnome("Arial Black 12").families,
            names(&["Arial Black", "Arial"])
        );
    }

    #[test]
    fn reads_a_kde_font() {
        assert_eq!(
            kde("Noto Sans,12,-1,5,50,0,0,0,0,0"),
            font(&["Noto Sans"], Some(16.))
        );
        assert_eq!(
            kde("Noto Sans,-1,15,5,50,0,0,0,0,0"),
            font(&["Noto Sans"], Some(15.))
        );
        assert_eq!(kde(""), font(&[], None));
    }

    #[test]
    fn kde_asks_its_own_key_first() {
        assert_eq!(Source::in_order("KDE"), [Source::Kde, Source::Gnome]);
        assert_eq!(
            Source::in_order("ubuntu:GNOME"),
            [Source::Gnome, Source::Kde]
        );
        assert_eq!(Source::in_order(""), [Source::Gnome, Source::Kde]);
    }

    #[test]
    fn follows_the_current_value_and_then_the_changes() {
        let values = |current: Option<&str>| {
            let changes = stream::iter(names(&["Inter"])).boxed();
            future::block_on(current_then(current.map(str::to_owned), changes).collect::<Vec<_>>())
        };
        assert_eq!(values(Some("Cantarell")), names(&["Cantarell", "Inter"]));
        assert_eq!(values(None), names(&["Inter"]));
    }

    #[test]
    fn takes_the_first_installed_candidate() {
        let installed = names(&["Arial", "Noto Sans"]);
        let candidates = names(&["Arial Black", "Arial"]);
        assert_eq!(
            first_installed(&candidates, &installed).map(String::as_str),
            Some("Arial")
        );
        assert_eq!(first_installed(&names(&["Nope"]), &installed), None);
    }
}
