//! Resource location, namespace isolation, and keybind ID validation.
//!
//! Sunny's rule: a resource location is exactly `namespace:path` with one colon.
//! Path allows only a-z 0-9 / . _ -. Preferred form for Lumen content: `lumen:<mod>/<name>`,
//! or `<pkg_id>:<name>` for `served_by = "lumen"` content `.smod` packages.

use std::cell::RefCell;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NamespaceScope {
    /// Content `.smod` package declaring `served_by = "lumen"`; only `<pkg_id>:*` is permitted.
    Served(String),
    /// Legacy drop-in folder/zip mod in `Lumen/`; only `lumen:*` is permitted.
    DropIn,
}

thread_local! {
    static ACTIVE_NAMESPACE_SCOPE: RefCell<Option<NamespaceScope>> = const { RefCell::new(None) };
}

/// RAII guard restoring the previous thread-local namespace scope on drop.
pub struct NamespaceScopeGuard {
    prev: Option<NamespaceScope>,
}

impl Drop for NamespaceScopeGuard {
    fn drop(&mut self) {
        ACTIVE_NAMESPACE_SCOPE.with(|cell| {
            *cell.borrow_mut() = self.prev.take();
        });
    }
}

/// Enter a per-mod namespace registration scope for the current thread.
pub fn enter_namespace_scope(scope: NamespaceScope) -> NamespaceScopeGuard {
    let prev = ACTIVE_NAMESPACE_SCOPE.with(|cell| cell.borrow_mut().replace(scope));
    NamespaceScopeGuard { prev }
}

/// Returns Ok(()) if `id` is a valid resource location (`namespace:path`).
pub fn validate_resource_location(id: &str) -> Result<(), String> {
    let Some((ns, path)) = id.split_once(':') else {
        return Err(format!(
            "invalid resource location '{}': must be namespace:path (one colon)",
            id
        ));
    };
    if ns.is_empty() || path.is_empty() {
        return Err(format!(
            "invalid resource location '{}': namespace and path must be non-empty",
            id
        ));
    }
    if ns.contains(':') || path.contains(':') {
        return Err(format!(
            "invalid resource location '{}': only one colon allowed",
            id
        ));
    }
    let valid_ns = ns.chars().all(|c| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' || c == '.'
    });
    if !valid_ns {
        return Err(format!(
            "invalid resource location '{}': namespace may only contain a-z 0-9 . _ -",
            id
        ));
    }
    let valid_path = path.chars().all(|c| {
        c.is_ascii_lowercase()
            || c.is_ascii_digit()
            || c == '/'
            || c == '.'
            || c == '_'
            || c == '-'
    });
    if !valid_path {
        return Err(format!(
            "invalid resource location '{}': path may only contain a-z 0-9 / . _ -",
            id
        ));
    }
    Ok(())
}

/// Validates `id` syntax and enforces that the active mod (if a namespace scope is active)
/// owns the declared namespace (`<pkg_id>:*` for served packages, `lumen:*` for drop-in mods).
pub fn validate_owned_resource_location(id: &str) -> Result<(), String> {
    validate_resource_location(id)?;
    let (ns, _) = id.split_once(':').unwrap();
    ACTIVE_NAMESPACE_SCOPE.with(|cell| match cell.borrow().as_ref() {
        Some(NamespaceScope::Served(pkg_id)) => {
            if ns != pkg_id {
                Err(format!(
                    "served package '{}' may only declare IDs in namespace '{}:*', got '{}'",
                    pkg_id, pkg_id, id
                ))
            } else {
                Ok(())
            }
        }
        Some(NamespaceScope::DropIn) => {
            if ns != "lumen" {
                Err(format!(
                    "drop-in Lumen mod may only declare IDs in namespace 'lumen:*', got '{}'",
                    id
                ))
            } else {
                Ok(())
            }
        }
        None => Ok(()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn served_package_scope_blocks_cross_namespace_spoofing() {
        let _g = enter_namespace_scope(NamespaceScope::Served("alpha_mod".into()));
        assert!(validate_owned_resource_location("alpha_mod:crusher").is_ok());
        assert!(validate_owned_resource_location("lumen:crusher").is_err());
        assert!(validate_owned_resource_location("beta_mod:crusher").is_err());
        assert!(validate_owned_resource_location("minecraft:dirt").is_err());
    }

    #[test]
    fn dropin_scope_allows_only_lumen_namespace() {
        let _g = enter_namespace_scope(NamespaceScope::DropIn);
        assert!(validate_owned_resource_location("lumen:demo/crusher").is_ok());
        assert!(validate_owned_resource_location("alpha_mod:crusher").is_err());
        assert!(validate_owned_resource_location("minecraft:stone").is_err());
    }
}
