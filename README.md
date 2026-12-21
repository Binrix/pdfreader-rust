# Blatt

Ein schneller PDF-Reader in Rust mit nacktem Kern: lesen, bearbeiten, speichern.
Alles Weitere kommt über Erweiterungen. „Blatt“ ist ein Arbeitstitel.

Konzept und klickbarer Prototyp der Oberfläche: [docs/konzept.html](docs/konzept.html)

## Aufbau

| Crate | Aufgabe |
|---|---|
| `blatt-pdf` | PDF-Kern: liest lazy (heute Kopf und `startxref`), später Objektmodell und Writer. Ohne Oberfläche. |
| `blatt-render` | `Renderer`-Trait, Kachelraster, Abbruch und Prioritäten. Das Backend (PDFium oder hayro) ist austauschbar. |
| `blatt-doc` | Dokumentzustand: jede Änderung ist ein `Command`, dazu Undo/Redo und Speicherstand. |
| `blatt-api` | Erweiterungs-API: `Extension`, `Host`, `Manifest`, Rechte, API-Version. |
| `blatt-plugin-host` | Installiert Erweiterungen, prüft die API-Version, verteilt Befehle und Ereignisse. |
| `blatt-app` | Die Anwendung (Binary `blatt`). Bis zum GUI-Spike ein kleines CLI. |

Abhängigkeiten zeigen nur nach unten, Erweiterungen sehen ausschließlich `blatt-api`.
Heute nutzt `blatt-app` nur `blatt-pdf`; die übrigen Crates kommen mit der Oberfläche dazu.

Test-PDFs für Benchmarks und Fuzzing gehören nach [corpus/](corpus/README.md).

## Entwickeln

Voraussetzung: Rust über [rustup](https://rustup.rs). Die Version steht in `rust-toolchain.toml`.

```powershell
cargo test --workspace
```

```powershell
cargo clippy --workspace --all-targets
```

```powershell
cargo run -p blatt-app -- pfad\zur\datei.pdf
```

## Nächste Schritte

1. Testkorpus sammeln.
2. Renderer-Spike: PDFium (über `pdfium-render`) und hayro hinter `blatt_render::Renderer` messen.
3. GUI-Spike: gekachelter Canvas in iced und Slint, Ziel 120 Hz beim Scrollen.

## Lizenz

MIT oder Apache-2.0, nach Wahl.
