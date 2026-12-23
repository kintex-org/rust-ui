//! Theme loading and dependency tracking for compile-time class checking.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use proc_macro2::{Literal, Span, TokenStream};
use quote::quote;
use rui_style::Theme;

/// Error codes used by the procedural macros (RUI3000-RUI3999).
pub use rui_template::RUI3001_VIEW_SYNTAX;
pub const RUI3002_UNKNOWN_EVENT: &str = "RUI3002";
pub const RUI3003_THEME_ERROR: &str = "RUI3003";
pub const RUI3004_VARIANTS_SYNTAX: &str = "RUI3004";
pub const RUI3005_COMPONENT_ERROR: &str = "RUI3005";
pub const RUI3006_STORY_STORE_ERROR: &str = "RUI3006";
pub const RUI3007_UNKNOWN_ROLE: &str = "RUI3007";

#[derive(Clone)]
pub struct ThemeContext {
    pub theme: Theme,
    pub has_theme_file: bool,
    pub error: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
struct ThemeStamp {
    len: u64,
    modified: Option<SystemTime>,
}

struct CachedTheme {
    stamp: Option<ThemeStamp>,
    context: ThemeContext,
}

fn cache() -> &'static Mutex<HashMap<PathBuf, CachedTheme>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedTheme>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn theme_stamp(path: &Path) -> Option<ThemeStamp> {
    let metadata = fs::metadata(path).ok()?;
    Some(ThemeStamp {
        len: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

fn manifest_dir() -> Option<PathBuf> {
    env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from)
}

/// Loads the theme from the consuming package's `theme.toml` or the defaults.
pub fn theme_context() -> ThemeContext {
    let Some(manifest) = manifest_dir() else {
        return ThemeContext {
            theme: Theme::default(),
            has_theme_file: false,
            error: None,
        };
    };
    let path = manifest.join("theme.toml");
    theme_context_for_path(&path)
}

fn theme_context_for_path(path: &Path) -> ThemeContext {
    let stamp = theme_stamp(path);
    let mut guard = cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(cached) = guard.get(path)
        && cached.stamp == stamp
    {
        return cached.context.clone();
    }
    let context = load_theme(path);
    guard.insert(
        path.to_path_buf(),
        CachedTheme {
            stamp,
            context: context.clone(),
        },
    );
    context
}

fn load_theme(path: &Path) -> ThemeContext {
    if !path.exists() {
        return ThemeContext {
            theme: Theme::default(),
            has_theme_file: false,
            error: None,
        };
    }
    match fs::read_to_string(path) {
        Ok(text) => match Theme::from_toml(&text) {
            Ok(theme) => ThemeContext {
                theme,
                has_theme_file: true,
                error: None,
            },
            Err(error) => ThemeContext {
                theme: Theme::default(),
                has_theme_file: true,
                error: Some(error.to_string()),
            },
        },
        Err(error) => ThemeContext {
            theme: Theme::default(),
            has_theme_file: true,
            error: Some(format!("cannot read {}: {error}", path.display())),
        },
    }
}

/// Emits a compile-time dependency on an absolute theme file path so Cargo
/// rebuilds the consuming crate whenever the file changes.
pub fn dependency_tokens_for_path(path: &Path) -> TokenStream {
    let literal = Literal::string(&path.to_string_lossy());
    quote! {
        const _: &[u8] = include_bytes!(#literal);
    }
}

/// Ensures the macro compilation depends on `theme.toml` and reruns on changes.
pub fn theme_dependency_tokens() -> TokenStream {
    let context = theme_context();
    if !context.has_theme_file {
        return TokenStream::new();
    }
    let Some(manifest) = manifest_dir() else {
        return TokenStream::new();
    };
    dependency_tokens_for_path(&manifest.join("theme.toml"))
}

/// Returns the loaded theme or a RUI3003 compile error.
pub fn theme_or_error(span: Span) -> Result<ThemeContext, syn::Error> {
    let context = theme_context();
    if let Some(message) = &context.error {
        return Err(syn::Error::new(
            span,
            format!("{RUI3003_THEME_ERROR}: invalid theme.toml: {message}"),
        ));
    }
    Ok(context)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependency_tokens_embed_absolute_include_bytes_path() {
        let tokens = dependency_tokens_for_path(Path::new("/work/app/theme.toml")).to_string();
        assert!(tokens.contains("include_bytes !"));
        assert!(tokens.contains("/work/app/theme.toml"));
    }

    #[test]
    fn cache_invalidates_when_theme_file_changes() {
        let dir = std::env::temp_dir().join(format!(
            "rui-theme-cache-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("theme.toml");
        fs::write(&path, "not valid = [").expect("write invalid theme");
        let first = theme_context_for_path(&path);
        assert!(first.error.is_some(), "invalid theme reports an error");

        fs::write(&path, "[color]\nbrand = \"#112233\"\n").expect("write valid theme");
        let second = theme_context_for_path(&path);
        assert!(second.error.is_none(), "valid replacement clears the error");
        assert!(second.has_theme_file);
        assert_eq!(
            second
                .theme
                .get_color("brand")
                .expect("brand")
                .light
                .to_u8(),
            [0x11, 0x22, 0x33, 0xff]
        );

        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&path, "[color]\nbrand = \"#445566\"\n").expect("rewrite same length theme");
        let third = theme_context_for_path(&path);
        assert_eq!(
            third.theme.get_color("brand").expect("brand").light.to_u8(),
            [0x44, 0x55, 0x66, 0xff]
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
