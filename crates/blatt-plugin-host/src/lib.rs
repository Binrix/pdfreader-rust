//! Plugin host of Blatt.
//!
//! Installs extensions, checks their API version, namespaces their command
//! ids (`extension.command`) and dispatches commands and events.
//!
//! Today it runs built-in Rust extensions. The WebAssembly runtime (wasmtime
//! with a time budget per call) will plug in as an adapter implementing
//! [`blatt_api::Extension`], so [`Registry`] does not need to change for it.

use std::fmt;

use blatt_api::{ApiVersion, Event, Extension, Host, Permissions};

/// Error returned by [`Registry::install`] and [`Registry::run`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostError {
    /// The extension requires an API version this host does not support.
    IncompatibleApi {
        extension: String,
        required: ApiVersion,
        host: ApiVersion,
    },
    /// An extension with the same id is already installed.
    DuplicateExtension(String),
    /// No installed extension contributes a command with this id.
    UnknownCommand(String),
    /// The extension reported a failure while running the command.
    CommandFailed { command: String, message: String },
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IncompatibleApi {
                extension,
                required,
                host,
            } => write!(f, "{extension} requires API {required}, host offers {host}"),
            Self::DuplicateExtension(id) => write!(f, "{id} is already installed"),
            Self::UnknownCommand(id) => write!(f, "unknown command {id}"),
            Self::CommandFailed { command, message } => write!(f, "{command}: {message}"),
        }
    }
}

impl std::error::Error for HostError {}

/// A command as shown in the command palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredCommand {
    /// Fully qualified id, such as `community.markdown-export.export-markdown`.
    pub id: String,
    /// Id of the contributing extension.
    pub extension: String,
    /// Local id within the extension, as passed to [`Extension::run_command`].
    pub command: String,
    pub title: String,
    pub keybinding: Option<String>,
}

// Built per call so an extension only ever sees its own permissions.
struct Ctx<'a> {
    extension: &'a str,
    permissions: &'a Permissions,
    notifications: &'a mut Vec<String>,
}

impl Host for Ctx<'_> {
    fn notify(&mut self, message: &str) {
        self.notifications
            .push(format!("{}: {message}", self.extension));
    }

    fn permissions(&self) -> &Permissions {
        self.permissions
    }
}

/// All installed extensions and their commands.
pub struct Registry {
    api: ApiVersion,
    extensions: Vec<Box<dyn Extension>>,
    commands: Vec<RegisteredCommand>,
    notifications: Vec<String>,
}

impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}

impl Registry {
    /// Creates an empty registry offering [`ApiVersion::CURRENT`].
    pub fn new() -> Self {
        Self::with_api(ApiVersion::CURRENT)
    }

    /// Creates an empty registry offering `api`.
    pub fn with_api(api: ApiVersion) -> Self {
        Self {
            api,
            extensions: Vec::new(),
            commands: Vec::new(),
            notifications: Vec::new(),
        }
    }

    /// Checks and activates an extension and registers its commands.
    ///
    /// # Errors
    ///
    /// Returns [`HostError::IncompatibleApi`] if the required API version is
    /// not supported and [`HostError::DuplicateExtension`] if the id is taken.
    /// The extension is not activated in either case.
    pub fn install(&mut self, mut ext: Box<dyn Extension>) -> Result<(), HostError> {
        let m = ext.manifest();
        if !self.api.supports(m.api) {
            return Err(HostError::IncompatibleApi {
                extension: m.id.clone(),
                required: m.api,
                host: self.api,
            });
        }
        if self.extensions.iter().any(|e| e.manifest().id == m.id) {
            return Err(HostError::DuplicateExtension(m.id.clone()));
        }
        let id = m.id.clone();
        let permissions = m.permissions.clone();
        let commands: Vec<RegisteredCommand> = m
            .commands
            .iter()
            .map(|c| RegisteredCommand {
                id: format!("{id}.{}", c.id),
                extension: id.clone(),
                command: c.id.clone(),
                title: c.title.clone(),
                keybinding: c.keybinding.clone(),
            })
            .collect();

        let mut ctx = Ctx {
            extension: &id,
            permissions: &permissions,
            notifications: &mut self.notifications,
        };
        ext.activate(&mut ctx);
        self.commands.extend(commands);
        self.extensions.push(ext);
        Ok(())
    }

    /// Returns the commands of all extensions in installation order.
    pub fn commands(&self) -> &[RegisteredCommand] {
        &self.commands
    }

    /// Returns the ids of all installed extensions in installation order.
    pub fn extension_ids(&self) -> impl Iterator<Item = &str> {
        self.extensions.iter().map(|e| e.manifest().id.as_str())
    }

    /// Runs a command by its fully qualified id.
    ///
    /// # Errors
    ///
    /// Returns [`HostError::UnknownCommand`] if no extension contributes
    /// `command_id`, and [`HostError::CommandFailed`] if the extension reports
    /// a failure.
    pub fn run(&mut self, command_id: &str) -> Result<(), HostError> {
        let unknown = || HostError::UnknownCommand(command_id.to_owned());
        let cmd = self
            .commands
            .iter()
            .find(|c| c.id == command_id)
            .ok_or_else(unknown)?;
        let (ext_id, local) = (cmd.extension.clone(), cmd.command.clone());
        let ext = self
            .extensions
            .iter_mut()
            .find(|e| e.manifest().id == ext_id)
            .ok_or_else(unknown)?;
        let permissions = ext.manifest().permissions.clone();
        let mut ctx = Ctx {
            extension: &ext_id,
            permissions: &permissions,
            notifications: &mut self.notifications,
        };
        ext.run_command(&local, &mut ctx)
            .map_err(|message| HostError::CommandFailed {
                command: command_id.to_owned(),
                message,
            })
    }

    /// Sends `event` to every installed extension in installation order.
    pub fn broadcast(&mut self, event: &Event) {
        for ext in &mut self.extensions {
            let id = ext.manifest().id.clone();
            let permissions = ext.manifest().permissions.clone();
            let mut ctx = Ctx {
                extension: &id,
                permissions: &permissions,
                notifications: &mut self.notifications,
            };
            ext.on_event(event, &mut ctx);
        }
    }

    /// Returns and clears the messages extensions sent since the last call.
    pub fn take_notifications(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notifications)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blatt_api::{CommandContribution, DocumentAccess, Manifest};

    struct Counter {
        manifest: Manifest,
        count: u32,
        pages: u32,
    }

    impl Counter {
        fn boxed(id: &str, api: ApiVersion) -> Box<Self> {
            Box::new(Self {
                manifest: Manifest {
                    id: id.into(),
                    name: "Counter".into(),
                    version: "1.0.0".into(),
                    api,
                    permissions: Permissions {
                        document: DocumentAccess::Read,
                        ..Permissions::default()
                    },
                    commands: vec![CommandContribution {
                        id: "count".into(),
                        title: "Count".into(),
                        keybinding: None,
                    }],
                },
                count: 0,
                pages: 0,
            })
        }
    }

    impl Extension for Counter {
        fn manifest(&self) -> &Manifest {
            &self.manifest
        }

        fn activate(&mut self, host: &mut dyn Host) {
            host.notify("ready");
        }

        fn run_command(&mut self, command: &str, host: &mut dyn Host) -> Result<(), String> {
            if command != "count" {
                return Err(format!("unknown command {command}"));
            }
            if host.permissions().document < DocumentAccess::Read {
                return Err("no read access".into());
            }
            self.count += 1;
            host.notify(&format!("{} · {} pages", self.count, self.pages));
            Ok(())
        }

        fn on_event(&mut self, event: &Event, _host: &mut dyn Host) {
            if let Event::DocumentOpened { page_count } = event {
                self.pages = *page_count;
            }
        }
    }

    #[test]
    fn install_registers_namespaced_commands() {
        let mut r = Registry::new();
        r.install(Counter::boxed("test.counter", ApiVersion::CURRENT))
            .unwrap();
        assert_eq!(r.commands()[0].id, "test.counter.count");
        assert_eq!(r.extension_ids().collect::<Vec<_>>(), ["test.counter"]);
        assert_eq!(r.take_notifications(), ["test.counter: ready"]);
    }

    #[test]
    fn run_dispatches_with_events_and_permissions() {
        let mut r = Registry::new();
        r.install(Counter::boxed("test.counter", ApiVersion::CURRENT))
            .unwrap();
        r.take_notifications();
        r.broadcast(&Event::DocumentOpened { page_count: 6 });
        r.run("test.counter.count").unwrap();
        r.run("test.counter.count").unwrap();
        assert_eq!(
            r.take_notifications(),
            ["test.counter: 1 · 6 pages", "test.counter: 2 · 6 pages"]
        );
    }

    #[test]
    fn rejects_incompatible_api() {
        let mut r = Registry::new();
        let err = r
            .install(Counter::boxed("old", ApiVersion { major: 0, minor: 0 }))
            .unwrap_err();
        assert!(matches!(err, HostError::IncompatibleApi { .. }));
        assert!(r.commands().is_empty());
    }

    #[test]
    fn rejects_duplicate() {
        let mut r = Registry::new();
        r.install(Counter::boxed("dup", ApiVersion::CURRENT))
            .unwrap();
        let err = r
            .install(Counter::boxed("dup", ApiVersion::CURRENT))
            .unwrap_err();
        assert_eq!(err, HostError::DuplicateExtension("dup".into()));
    }

    #[test]
    fn unknown_command() {
        let mut r = Registry::new();
        assert_eq!(
            r.run("nope").unwrap_err(),
            HostError::UnknownCommand("nope".into())
        );
    }
}
