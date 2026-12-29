//! Files that need a password are read like all others once they have got it.

use blatt_testkit::locked;
use blatt_text::{Error, PdfFile, SearchQuery, Target, TextDocument};

#[test]
fn everything_in_a_locked_file_can_be_read() {
    for (name, data) in locked::FILES {
        for password in [locked::USER, locked::OWNER] {
            let file = PdfFile::new(data).with_password(password);
            let doc = TextDocument::open(&file).expect(name);
            assert_eq!(doc.page_count(), 2);

            let found = doc.find_all(&SearchQuery::new("tür").unwrap());
            assert_eq!(found.len(), 1, "{name}");
            let text = doc.page_text(0).unwrap();
            let line: String = text.chars.iter().map(|c| c.c).collect();
            assert_eq!(
                line.replace(' ', ""),
                locked::TEXT.replace(' ', ""),
                "{name}"
            );

            let outline = doc.outline();
            assert_eq!(outline[0].title, "Zur zweiten Tür", "{name}");
            assert_eq!(doc.page_labels().unwrap(), ["i", "ii"]);
            let links = doc.links(0).unwrap();
            let address =
                |t: &Target| matches!(t, Target::Uri(uri) if uri == "https://example.org/");
            assert!(links.len() == 2 && address(&links[1].target), "{name}");
        }
    }
}

#[test]
fn the_wrong_password_opens_nothing_and_is_not_repeated() {
    for (name, data) in locked::FILES {
        for wrong in ["", "Not this one"] {
            let file = PdfFile::new(data).with_password(wrong);
            let error = TextDocument::open(&file).unwrap_err();
            assert!(matches!(error, Error::Load(_)), "{name}");
            assert!(!format!("{error} {error:?}").contains("Not this one"));
        }
    }
}
