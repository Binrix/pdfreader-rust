//! Extension API of Blatt: the only door between the core and extensions.
//!
//! Built-in features implement [`Extension`] directly in Rust. WebAssembly
//! plugins get an adapter in the plugin host that implements the same trait,
//! so the core exercises its own API from day one.
//!
//! Extension points today are commands and events. Tools, panels, render
//! filters and file formats will follow as further contributions in the
//! [`Manifest`].

use std::fmt;

/// Version of the extension API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ApiVersion {
    pub major: u16,
    pub minor: u16,
}

impl ApiVersion {
    /// The version offered by this core.
    pub const CURRENT: Self = Self { major: 0, minor: 1 };

    /// Returns `true` if a host offering `self` can run an extension that requires `required`.
    ///
    /// - In 0.x every minor version is its own, unstable API, so only exact matches pass.
    /// - From 1.0 on, a host runs everything from its own major version up to its
    ///   own minor version, and everything from the previous major version.
    ///
    /// # Examples
    ///
    /// ```
    /// use blatt_api::ApiVersion;
    ///
    /// let host = ApiVersion { major: 2, minor: 3 };
    /// assert!(host.supports(ApiVersion { major: 1, minor: 9 }));
    /// assert!(!host.supports(ApiVersion { major: 2, minor: 4 }));
    /// ```
    pub fn supports(self, required: Self) -> bool {
        if self.major == 0 {
            return required == self;
        }
        if required.major == self.major {
            return required.minor <= self.minor;
        }
        required.major.checked_add(1) == Some(self.major)
    }
}

impl fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Access to the open document, ordered `None < Read < Write`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum DocumentAccess {
    #[default]
    None,
    Read,
    Write,
}

/// Permissions an extension requests in its manifest. The default grants nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Permissions {
    pub document: DocumentAccess,
    pub filesystem: bool,
    pub network: bool,
}

/// A command for the command palette, menus and key bindings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandContribution {
    /// Unique within the extension, such as `export-markdown`.
    pub id: String,
    pub title: String,
    pub keybinding: Option<String>,
}

/// Self-description of an extension; mirrors `plugin.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Globally unique, such as `community.markdown-export`.
    pub id: String,
    pub name: String,
    pub version: String,
    /// Required API version, checked with [`ApiVersion::supports`].
    pub api: ApiVersion,
    pub permissions: Permissions,
    pub commands: Vec<CommandContribution>,
}

/// Events the core broadcasts to extensions.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    DocumentOpened { page_count: u32 },
    DocumentSaved,
    CurrentPageChanged { page: u32 },
}

/// The view of the core an extension gets during a call.
pub trait Host {
    /// Shows a short message to the user.
    fn notify(&mut self, message: &str);

    /// Returns the permissions granted to the calling extension.
    fn permissions(&self) -> &Permissions;
}

/// An extension, either built in or loaded as a plugin.
pub trait Extension: Send {
    /// Returns the manifest. Must return the same manifest for the lifetime of the extension.
    fn manifest(&self) -> &Manifest;

    /// Called once after installation.
    fn activate(&mut self, _host: &mut dyn Host) {}

    /// Runs one of the extension's own commands, identified by its local id from the manifest.
    ///
    /// # Errors
    ///
    /// Returns a user-facing message if the command fails.
    fn run_command(&mut self, command: &str, host: &mut dyn Host) -> Result<(), String>;

    /// Called for every broadcast [`Event`].
    fn on_event(&mut self, _event: &Event, _host: &mut dyn Host) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn v(major: u16, minor: u16) -> ApiVersion {
        ApiVersion { major, minor }
    }

    #[test]
    fn zero_x_needs_exact_match() {
        assert!(v(0, 1).supports(v(0, 1)));
        assert!(!v(0, 2).supports(v(0, 1)));
        assert!(!v(0, 1).supports(v(0, 2)));
    }

    #[test]
    fn stable_supports_current_and_previous_major() {
        let host = v(2, 3);
        assert!(host.supports(v(2, 0)));
        assert!(host.supports(v(2, 3)));
        assert!(!host.supports(v(2, 4)), "too new");
        assert!(host.supports(v(1, 9)), "previous major");
        assert!(!host.supports(v(0, 1)), "too old");
        assert!(!host.supports(v(3, 0)));
    }

    #[test]
    fn access_is_ordered() {
        assert!(DocumentAccess::Write > DocumentAccess::Read);
        assert!(DocumentAccess::Read > DocumentAccess::None);
        assert_eq!(Permissions::default().document, DocumentAccess::None);
    }
}
