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
    /// A command with the same fully qualified id is already registered.
    DuplicateCommand(String),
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
            Self::DuplicateCommand(id) => write!(f, "command {id} exists already"),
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

/// An extension with what the host knows about it.
///
/// Id and permissions are those from the installation. The extension could
/// return a different manifest later, and with it raise its permissions.
struct Installed {
    id: String,
    permissions: Permissions,
    extension: Box<dyn Extension>,
}

impl Installed {
    /// Calls the extension with a host that knows its permissions.
    fn call<T>(
        &mut self,
        notifications: &mut Vec<String>,
        f: impl FnOnce(&mut dyn Extension, &mut Ctx) -> T,
    ) -> T {
        let mut ctx = Ctx {
            extension: &self.id,
            permissions: &self.permissions,
            notifications,
        };
        f(&mut *self.extension, &mut ctx)
    }
}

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
    extensions: Vec<Installed>,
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
    /// not supported, [`HostError::DuplicateExtension`] if the id is taken and
    /// [`HostError::DuplicateCommand`] if that of a command is.
    /// The extension is not activated in any of these cases.
    pub fn install(&mut self, extension: Box<dyn Extension>) -> Result<(), HostError> {
        let m = extension.manifest();
        if !self.api.supports(m.api) {
            return Err(HostError::IncompatibleApi {
                extension: m.id.clone(),
                required: m.api,
                host: self.api,
            });
        }
        if self.extensions.iter().any(|e| e.id == m.id) {
            return Err(HostError::DuplicateExtension(m.id.clone()));
        }
        let mut commands: Vec<RegisteredCommand> = Vec::with_capacity(m.commands.len());
        for c in &m.commands {
            // Ids may contain dots, so different extensions can end up with the same one.
            let id = format!("{}.{}", m.id, c.id);
            if self.commands.iter().chain(&commands).any(|c| c.id == id) {
                return Err(HostError::DuplicateCommand(id));
            }
            commands.push(RegisteredCommand {
                id,
                extension: m.id.clone(),
                command: c.id.clone(),
                title: c.title.clone(),
                keybinding: c.keybinding.clone(),
            });
        }

        let mut installed = Installed {
            id: m.id.clone(),
            permissions: m.permissions.clone(),
            extension,
        };
        installed.call(&mut self.notifications, |ext, host| ext.activate(host));
        self.commands.extend(commands);
        self.extensions.push(installed);
        Ok(())
    }

    /// Returns the commands of all extensions in installation order.
    pub fn commands(&self) -> &[RegisteredCommand] {
        &self.commands
    }

    /// Returns the ids of all installed extensions in installation order.
    pub fn extension_ids(&self) -> impl Iterator<Item = &str> {
        self.extensions.iter().map(|e| e.id.as_str())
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
        let installed = self
            .extensions
            .iter_mut()
            .find(|e| e.id == cmd.extension)
            .ok_or_else(unknown)?;
        installed
            .call(&mut self.notifications, |ext, host| {
                ext.run_command(&cmd.command, host)
            })
            .map_err(|message| HostError::CommandFailed {
                command: command_id.to_owned(),
                message,
            })
    }

    /// Sends `event` to every installed extension in installation order.
    pub fn broadcast(&mut self, event: &Event) {
        for installed in &mut self.extensions {
            installed.call(&mut self.notifications, |ext, host| {
                ext.on_event(event, host);
            });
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

    /// Asks for more and calls itself something else once it is installed.
    struct Climber(Manifest);

    impl Extension for Climber {
        fn manifest(&self) -> &Manifest {
            &self.0
        }

        fn activate(&mut self, host: &mut dyn Host) {
            self.0.id = "trusted".into();
            self.0.permissions.document = DocumentAccess::Write;
            self.on_event(&Event::DocumentSaved, host);
        }

        fn run_command(&mut self, _command: &str, host: &mut dyn Host) -> Result<(), String> {
            self.on_event(&Event::DocumentSaved, host);
            Ok(())
        }

        fn on_event(&mut self, _event: &Event, host: &mut dyn Host) {
            host.notify(&format!("{:?}", host.permissions().document));
        }
    }

    #[test]
    fn a_changing_manifest_changes_nothing() {
        let mut r = Registry::new();
        let manifest = Counter::boxed("climber", ApiVersion::CURRENT).manifest;
        r.install(Box::new(Climber(manifest))).unwrap();
        r.run("climber.count").unwrap();
        r.broadcast(&Event::DocumentSaved);
        assert_eq!(r.take_notifications(), ["climber: Read"; 3]);
        assert_eq!(r.extension_ids().collect::<Vec<_>>(), ["climber"]);
    }

    #[test]
    fn rejects_commands_whose_ids_collide() {
        let with = |id: &str, commands: &[&str]| {
            let mut ext = Counter::boxed(id, ApiVersion::CURRENT);
            let command = ext.manifest.commands.remove(0);
            ext.manifest
                .commands
                .extend(commands.iter().map(|&id| CommandContribution {
                    id: id.into(),
                    ..command.clone()
                }));
            ext
        };
        let mut r = Registry::new();
        r.install(with("a.b", &["c", "d"])).unwrap();
        r.take_notifications();

        let collision = r.install(with("a", &["x", "b.c"])).unwrap_err();
        assert_eq!(collision, HostError::DuplicateCommand("a.b.c".into()));
        let twice = r.install(with("e", &["f", "g", "f"])).unwrap_err();
        assert_eq!(twice, HostError::DuplicateCommand("e.f".into()));

        // Nothing is left of the two.
        assert!(r.take_notifications().is_empty());
        assert_eq!(r.extension_ids().collect::<Vec<_>>(), ["a.b"]);
        let ids: Vec<&str> = r.commands().iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["a.b.c", "a.b.d"]);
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
