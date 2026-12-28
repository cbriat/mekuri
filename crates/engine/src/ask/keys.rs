//! API keys for Ask: in the macOS Keychain when the person saves one, else from the provider's
//! usual environment variable. Elsewhere a key typed into the app is kept for the run only.

use super::Provider;

#[cfg(target_os = "macos")]
const SERVICE: &str = "Mekuri AI";

/// The key saved for `provider`, if any.
pub fn saved(provider: Provider) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let bytes = security_framework::passwords::get_generic_password(SERVICE, provider.id()).ok()?;
        String::from_utf8(bytes).ok().filter(|k| !k.trim().is_empty())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = provider;
        None
    }
}

/// Keep `key` for `provider` in the Keychain. Refused where there is no Keychain.
pub fn save(provider: Provider, key: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        security_framework::passwords::set_generic_password(SERVICE, provider.id(), key.trim().as_bytes()).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (provider, key);
        Err("keys can be saved only on macOS; set the provider's environment variable instead".into())
    }
}

/// Forget the saved key of `provider` (nothing saved is not an error).
pub fn forget(provider: Provider) {
    #[cfg(target_os = "macos")]
    {
        let _ = security_framework::passwords::delete_generic_password(SERVICE, provider.id());
    }
    #[cfg(not(target_os = "macos"))]
    let _ = provider;
}

/// From the environment: the first of the provider's usual variables that is set.
pub fn from_environment(provider: Provider) -> Option<String> {
    provider.key_variables().iter().find_map(|v| std::env::var(v).ok().filter(|k| !k.trim().is_empty())).map(|k| k.trim().to_string())
}
