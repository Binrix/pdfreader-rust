//! Which addresses a document may open, and opening them.
//!
//! The document is not trusted, and what it opens leaves the program. So an
//! address has to be of a kind that is allowed, not just of none that is
//! forbidden. It is opened exactly as it is shown: parsed by the rules that
//! browsers follow, and written with nothing but the characters of RFC 3986.
//! That leaves no quotes, spaces or line breaks that a program further down
//! the line could take for something else.

use std::fmt;
use std::sync::Arc;
use std::thread;

use url::{ParseError, Url};

use crate::document::{Message, Outbox};

/// Longest address in bytes; Windows opens none beyond 2,083.
const LIMIT: usize = 2048;
/// Longest part of an address to show; the rest does not tell where it leads.
const SHOWN: usize = 200;
/// Longest part of the server's name to show, so that its end fits into the smallest window.
const SHOWN_SERVER: usize = 40;
/// Parts of a message that a link may fill in. Others make some mail programs attach files.
const MAIL_FIELDS: [&str; 5] = ["to", "cc", "bcc", "subject", "body"];

/// An address of the web or of a mailbox that may be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address(String);

/// Why an address is not opened, worded to follow “This link was not opened: ”.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    ControlCharacters,
    TooLong,
    /// It does not say what kind of address it is, such as a path or `www.example.org`.
    Incomplete,
    Invalid,
    /// Of a kind that is not allowed.
    Kind(String),
    UserName,
    MailField,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ControlCharacters => "its address contains control characters",
            Self::TooLong => "its address is too long",
            Self::Incomplete => "its address does not begin with “https:”, “http:” or “mailto:”",
            Self::Invalid => "its address is not valid",
            Self::Kind(kind) => {
                return write!(
                    f,
                    "Blatt opens addresses of the web and of mailboxes, but not “{}:”",
                    shorten(kind, 20)
                );
            }
            Self::UserName => "its address contains a user name, which can hide where it leads",
            Self::MailField => "it would fill in more than the text of a message",
        })
    }
}

impl std::error::Error for Refusal {}

impl Address {
    /// Checks the address of a link and brings it into the form in which it is shown and opened.
    ///
    /// # Errors
    ///
    /// Returns why the address must not be opened.
    pub fn new(uri: &str) -> Result<Self, Refusal> {
        let uri = uri.trim_matches(' ');
        if uri.contains(char::is_control) {
            // Parsers of URLs drop line breaks and tabs without a word.
            return Err(Refusal::ControlCharacters);
        }
        if uri.len() > LIMIT {
            return Err(Refusal::TooLong);
        }
        let url = Url::parse(uri).map_err(|e| match e {
            ParseError::RelativeUrlWithoutBase => Refusal::Incomplete,
            _ => Refusal::Invalid,
        })?;
        match url.scheme() {
            "http" | "https" => {
                if !url.username().is_empty() || url.password().is_some() {
                    return Err(Refusal::UserName);
                }
            }
            "mailto" => {
                if !url.cannot_be_a_base() {
                    return Err(Refusal::Invalid);
                }
                let is_known =
                    |name: &str| MAIL_FIELDS.iter().any(|f| f.eq_ignore_ascii_case(name));
                if !url.query_pairs().all(|(name, _)| is_known(&name)) {
                    return Err(Refusal::MailField);
                }
            }
            kind => return Err(Refusal::Kind(kind.into())),
        }
        let address = encode_rest(url.as_str());
        if address.len() > LIMIT {
            return Err(Refusal::TooLong);
        }
        Ok(Self(address))
    }

    /// Returns the address as it is opened.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the address for the user, in which the end of the server's name is never missing.
    ///
    /// That end says whose server it is, while a deceiver is free to choose what comes before.
    pub fn shown(&self) -> String {
        let (kind, rest) = self.0.split_once("://").unwrap_or(("", &self.0));
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        if kind.is_empty() || end <= SHOWN_SERVER {
            return shorten(&self.0, SHOWN);
        }
        // The address is ASCII, so any place in it is between two characters.
        let from_server = &rest[end - SHOWN_SERVER..];
        shorten(&format!("{kind}://…{from_server}"), SHOWN)
    }
}

/// Encodes every character that has no place in an address, which the parser leaves in some parts.
fn encode_rest(address: &str) -> String {
    let mut out = String::with_capacity(address.len());
    for byte in address.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Returns a refused address for the user, without anything that would change how it looks.
pub fn harmless(uri: &str) -> String {
    let is_plain = |c: char| c.is_ascii_graphic() || c == ' ' || c.is_alphanumeric();
    let plain = |c| {
        if is_plain(c) {
            c
        } else {
            char::REPLACEMENT_CHARACTER
        }
    };
    let start: String = uri.chars().take(SHOWN + 1).map(plain).collect();
    shorten(&start, SHOWN)
}

fn shorten(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

/// Hands an address to the program that the system has for it, or tells why that failed.
pub type Opener = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// Returns the way to open addresses with the system.
///
/// Programs built for measuring only print them, so that scripts can click on links.
pub fn system_opener() -> Opener {
    if cfg!(feature = "bench") {
        return Arc::new(|address| {
            println!("OPEN {address}");
            Ok(())
        });
    }
    // `ShellExecuteExW` on Windows: there is no command line for the address to break out of.
    Arc::new(|address| open::that_detached(address).map_err(|e| e.to_string()))
}

/// Opens an address on a thread of its own, because the system can take its time.
///
/// Only failure is reported, as [`Message::NotOpened`].
pub fn open(address: Address, opener: &Opener, outbox: Outbox) {
    let opener = Arc::clone(opener);
    let answer = outbox.clone();
    let opening = thread::Builder::new()
        .name("open address".into())
        .spawn(move || {
            if let Err(reason) = opener(address.as_str()) {
                answer.send(Message::NotOpened { reason });
            }
        });
    if let Err(e) = opening {
        let reason = e.to_string();
        outbox.send(Message::NotOpened { reason });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use super::*;
    use crate::document;

    fn opened(uri: &str) -> String {
        match Address::new(uri) {
            Ok(address) => address.as_str().into(),
            Err(e) => panic!("{uri:?} is refused: {e}"),
        }
    }

    fn refused(uri: &str) -> Refusal {
        match Address::new(uri) {
            Ok(address) => panic!("{uri:?} opens {address:?}"),
            Err(e) => e,
        }
    }

    #[test]
    fn web_and_mail_addresses_are_opened() {
        for uri in [
            "https://example.org/",
            "http://example.org:8080/a/b?c=d&e=%20f#g",
            "https://[2001:db8::1]/",
            "mailto:someone@example.org",
            "mailto:a@example.org,b@example.org?subject=Hello%20you&cc=c@example.org&body=x",
        ] {
            assert_eq!(opened(uri), uri);
        }
        assert_eq!(opened("https://example.org"), "https://example.org/");
    }

    #[test]
    fn upper_case_changes_nothing() {
        for (uri, expected) in [
            ("HTTPS://Example.ORG/Path", "https://example.org/Path"),
            (
                "MailTo:Me@example.org?SUBJECT=x",
                "mailto:Me@example.org?SUBJECT=x",
            ),
        ] {
            assert_eq!(opened(uri), expected);
        }
        assert_eq!(refused("FILE:///C:/x"), Refusal::Kind("file".into()));
        let script = refused("JavaScript:alert(1)");
        assert_eq!(script, Refusal::Kind("javascript".into()));
    }

    #[test]
    fn other_kinds_are_refused() {
        for (uri, kind) in [
            ("file:///C:/folder/program.exe", "file"),
            ("file://server/share/program.exe", "file"),
            ("javascript:alert(1)", "javascript"),
            ("data:text/html,hello", "data"),
            ("ftp://example.org/", "ftp"),
            ("some-program:/option", "some-program"),
            ("shell:startup", "shell"),
            ("view-source:https://example.org", "view-source"),
            ("C:\\folder\\program.exe", "c"),
            ("C:/folder/program.exe", "c"),
            ("tel:+4912345", "tel"),
        ] {
            assert_eq!(refused(uri), Refusal::Kind(kind.into()), "{uri}");
        }
    }

    #[test]
    fn incomplete_and_broken_addresses_are_refused() {
        for uri in [
            "",
            "   ",
            "\\\\server\\share\\program.exe",
            "//example.org/x",
            "/folder/file",
            "..\\program.exe",
            "www.example.org",
            "?x",
            ":https://example.org",
            "\u{202E}https://example.org",
            // The first letter is a wide one.
            "ｈttps://example.org",
        ] {
            assert_eq!(refused(uri), Refusal::Incomplete, "{uri}");
        }
        for uri in [
            "https://",
            "http://?x",
            "https://exa mple.org/",
            "https://a:b/",
            "mailto://a@b/c",
        ] {
            assert_eq!(refused(uri), Refusal::Invalid, "{uri}");
        }
    }

    #[test]
    fn spaces_around_do_not_matter_and_those_inside_are_encoded() {
        for (uri, expected) in [
            (
                "  https://example.org/my file.pdf ",
                "https://example.org/my%20file.pdf",
            ),
            (
                "mailto:a@example.org?subject=a b",
                "mailto:a@example.org?subject=a%20b",
            ),
        ] {
            assert_eq!(opened(uri), expected);
        }
        assert_eq!(refused("java script:x"), Refusal::Incomplete);
    }

    #[test]
    fn control_characters_are_refused_wherever_they_are() {
        for uri in [
            "https://example.org/\r\nHost: x",
            "https://example.org\n",
            "\thttps://example.org",
            "ht\ntps://example.org",
            "java\nscript:alert(1)",
            "https://example.org/\0x",
            "https://example.org/\u{7F}",
            "https://example.org/\u{85}",
        ] {
            assert_eq!(refused(uri), Refusal::ControlCharacters, "{uri:?}");
        }
    }

    #[test]
    fn unicode_is_opened_and_shown_as_what_it_stands_for() {
        for (uri, expected) in [
            // The first letter is Cyrillic.
            ("https://аpple.com/", "https://xn--pple-43d.com/"),
            // The slash after “org” is none, so the server is another one.
            (
                "https://example.org\u{2044}x.example/",
                "https://example.xn--orgx-2g7a.example/",
            ),
            (
                "https://bücher.example/ü?ß",
                "https://xn--bcher-kva.example/%C3%BC?%C3%9F",
            ),
            // From here on, text runs the other way.
            (
                "https://example.org/\u{202E}fdp.txt",
                "https://example.org/%E2%80%AEfdp.txt",
            ),
        ] {
            assert_eq!(opened(uri), expected);
        }
        assert!(opened("mailto:jörg@example.org").is_ascii());
    }

    #[test]
    fn nothing_that_means_something_to_a_command_line_is_left() {
        for uri in [
            "https://example.org/\"%1\" --flag <x> `y` ^z| \\",
            "https://example.org/?\"a b\" <c> \\ ^ | `",
            "https://example.org/#\"a b\" <c> \\ ^ | `",
            "mailto:\"a b\"@example.org \" --flag \\x",
            "mailto:a@example.org?subject=\" --flag \\x\" <y> | ^ `",
        ] {
            let address = opened(uri);
            let special = ['"', ' ', '<', '>', '\\', '^', '|', '`'];
            assert!(!address.contains(special), "{address}");
            assert_eq!(opened(&address), address);
        }
    }

    #[test]
    fn very_long_addresses_are_refused() {
        let long = |length| format!("https://example.org/{}", "x".repeat(length - 20));
        assert_eq!(opened(&long(LIMIT)).len(), LIMIT);
        assert_eq!(refused(&long(LIMIT + 1)), Refusal::TooLong);
        // Encoding makes it longer.
        let grows = format!("https://example.org/{}", " x".repeat(LIMIT / 3));
        assert_eq!(refused(&grows), Refusal::TooLong);
        assert_eq!(refused(&"x".repeat(100_000)), Refusal::TooLong);
    }

    #[test]
    fn a_user_name_cannot_pose_as_the_server() {
        for uri in [
            "https://bank.example@boese.example",
            "https://bank.example:443@boese.example/login",
            "https://bank.example%2Flogin@boese.example/",
            "http:bank.example@boese.example",
            "https://:secret@boese.example/",
        ] {
            assert_eq!(refused(uri), Refusal::UserName, "{uri}");
        }
        let encoded = refused("https://bank.example%40boese.example/");
        assert_eq!(encoded, Refusal::Invalid);
        for (uri, expected) in [
            // Browsers take these for slashes.
            (
                "https:\\\\boese.example\\@bank.example",
                "https://boese.example/@bank.example",
            ),
            ("http:boese.example", "http://boese.example/"),
            ("http://2130706433/", "http://127.0.0.1/"),
        ] {
            assert_eq!(opened(uri), expected);
        }
    }

    #[test]
    fn mail_links_cannot_attach_files() {
        for field in ["attach", "attachment", "Attach", "%61ttach", "x-mailer", ""] {
            let uri = format!("mailto:a@example.org?subject=x&{field}=C:\\private.txt");
            assert_eq!(refused(&uri), Refusal::MailField, "{uri}");
        }
    }

    #[test]
    fn the_end_of_the_server_name_is_always_shown() {
        let shown = |uri: &str| Address::new(uri).unwrap().shown();
        for uri in ["https://example.org/a?b", "mailto:a@example.org"] {
            assert_eq!(shown(uri), uri);
        }
        let labels = "bank-example-login.".repeat(5);
        let deceiving = shown(&format!(
            "https://{labels}boese.example/https://bank.example/"
        ));
        assert!(deceiving.starts_with("https://…"), "{deceiving}");
        let server = deceiving.find(".boese.example/").unwrap();
        assert!(server < 50, "{deceiving}");
        let long = shown(&format!("https://example.org/{}", "x".repeat(1000)));
        assert_eq!(long.chars().count(), SHOWN + 1);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn refused_addresses_are_shown_without_tricks() {
        assert_eq!(harmless("file:///C:/ä b"), "file:///C:/ä b");
        let tricks = harmless("a\u{202E}b\nc\u{200B}");
        assert_eq!(tricks, "a\u{FFFD}b\u{FFFD}c\u{FFFD}");
        assert_eq!(harmless(&"x".repeat(9999)).chars().count(), SHOWN + 1);
        let kind = refused(&format!("{}:x", "x".repeat(500))).to_string();
        assert!(kind.chars().count() < 100, "{kind}");
    }

    #[test]
    fn addresses_reach_the_system_as_they_are_and_failure_is_reported() {
        let (outbox, inbox) = document::channel(|| {});
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let opener: Opener = Arc::new(move |address| {
            log.lock().unwrap().push(address.to_owned());
            if address.contains("bad") {
                Err("no program".into())
            } else {
                Ok(())
            }
        });
        let uris = ["https://example.org/bad", "https://example.org/good"];
        for uri in uris {
            open(Address::new(uri).unwrap(), &opener, outbox.clone());
        }
        drop((outbox, opener));
        match inbox.wait(Duration::from_secs(20)) {
            Some(Message::NotOpened { reason }) => assert_eq!(reason, "no program"),
            _ => panic!("expected the failure"),
        }
        assert!(inbox.wait(Duration::from_secs(20)).is_none());
        let mut seen = seen.lock().unwrap().clone();
        seen.sort();
        assert_eq!(seen, uris);
    }
}
