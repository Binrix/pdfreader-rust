# Blatt

Ein schneller PDF-Reader in Rust mit nacktem Kern: lesen, bearbeiten, speichern.
Alles Weitere kommt über Erweiterungen. „Blatt“ ist ein Arbeitstitel.

Konzept und klickbarer Prototyp der Oberfläche: [docs/konzept.html](docs/konzept.html)

## Aufbau

| Crate | Aufgabe |
|---|---|
| `blatt-pdf` | PDF-Kern: liest lazy (heute Kopf und `startxref`), später Objektmodell und Writer. Ohne Oberfläche. |
| `blatt-render` | `Renderer`-Trait, Kachelraster, Abbruch und Prioritäten. Das Backend (PDFium oder hayro) ist austauschbar. |
| `blatt-render-pdfium` | PDFium-Backend: ein Worker-Thread besitzt Bibliothek und Dokumente, Aufrufe laufen als Nachrichten. |
| `blatt-render-hayro` | hayro-Backend (reines Rust): ein Worker-Thread pro Dokument, optional mehrere Raster-Threads pro Seite. |
| `blatt-view` | Viewer-Kern ohne Oberfläche: Seitenlayout, Kachel-Cache mit Speicherbudget, Planer und Ersatzkacheln beim Zoom. |
| `blatt-text` | Text mit Positionen, Suche, Gliederung, Seitenbeschriftungen und Links. |
| `blatt-doc` | Dokumentzustand: jede Änderung ist ein `Command`, dazu Undo/Redo und Speicherstand. |
| `blatt-api` | Erweiterungs-API: `Extension`, `Host`, `Manifest`, Rechte, API-Version. |
| `blatt-plugin-host` | Installiert Erweiterungen, prüft die API-Version, verteilt Befehle und Ereignisse. |
| `blatt-dialog` | Dateidialog von Windows, der die gewählte Datei ohne Wartezeit meldet. |
| `blatt-print` | Drucken: Einpassen auf das Papier, Seiten in Druckauflösung, Druckdialog und Drucker von Windows. `unsafe` steht nur hier, in `blatt-dialog` und im Pixeltest. |
| `blatt-testkit` | Nur für Tests: kleine Test-PDFs und gemeinsame Prüfungen für jeden `Renderer`. |
| `blatt-app` | Die Anwendung (Binary `blatt`): Slint-Fenster mit Öffnen, Scrollen, Blättern, Einzel- und Doppelseite, Zoom, Suche mit Trefferliste, Gliederung, Miniaturen, Links, Kopieren von Text, zuletzt geöffneten Dateien und Drucken (unter Windows). |

Abhängigkeiten zeigen nur nach unten, Erweiterungen sehen ausschließlich `blatt-api`.
Heute nutzt `blatt-app` nur `blatt-view`, `blatt-text`, `blatt-render`, `blatt-render-hayro` und unter Windows `blatt-dialog` und `blatt-print`; Bearbeiten und Erweiterungen sind noch nicht angebunden.

Test-PDFs für Benchmarks und Fuzzing gehören nach [corpus/](corpus/README.md). Sie werden nicht eingecheckt; `.\tools\fetch-corpus.ps1` lädt 100 frei lizenzierte Dateien (114 MB) und prüft ihre Prüfsummen.

Unter [spikes/](spikes) liegen Wegwerf-Prototypen außerhalb des Workspace: `gui-slint` ist der Slint-Prototyp aus dem Toolkit-Vergleich ([docs/spike-gui.md](docs/spike-gui.md); der iced-Gegenpart ist nach der Entscheidung entfernt und liegt in der Git-Historie), das Programm `tiles` darin prüft Kacheln, Nachrendern und Zoom unter Last ([docs/spike-gui-2.md](docs/spike-gui-2.md)) sowie Startzeit und Nachschärfen ([docs/spike-gui-3.md](docs/spike-gui-3.md)). Sie bauen getrennt, damit `cargo test --workspace` schnell bleibt.

## Entwickeln

Voraussetzung: Rust über [rustup](https://rustup.rs). Die Version steht in `rust-toolchain.toml`.

```powershell
cargo test --workspace
```

```powershell
cargo clippy --workspace --all-targets
```

Ein Git-Hook prüft vor jedem Commit die Formatierung (`cargo fmt --all --check`). Einmalig einschalten, gilt dann für alle Worktrees:

```powershell
git config core.hooksPath .githooks
```

```powershell
cargo run --release -p blatt-app -- pfad\zur\datei.pdf
```

Bedienung, Aufbau und Messwerte der App: [docs/oberflaeche.md](docs/oberflaeche.md), Suche und Seitenleiste: [docs/suche-seitenleiste.md](docs/suche-seitenleiste.md), Trefferliste: [docs/trefferliste.md](docs/trefferliste.md), Einzel- und Doppelseite: [docs/seitenanordnung.md](docs/seitenanordnung.md), Text auswählen und kopieren: [docs/textauswahl.md](docs/textauswahl.md), Links: [docs/links.md](docs/links.md), zuletzt geöffnete Dateien: [docs/zuletzt-geoeffnet.md](docs/zuletzt-geoeffnet.md), Drucken: [docs/drucken.md](docs/drucken.md)

Der Pixeltest vergleicht jedes gezeichnete Bild mit dem, was der Viewer-Kern verlangt. Er öffnet dreimal nacheinander ein Fenster, dauert zusammen etwa drei Minuten und läuft nur auf Anforderung:

```powershell
cargo test --release -p blatt-app --features pixel-check --test pixels -- --ignored
```

## Renderer-Spike

PDFium wird nicht eingecheckt. Das Skript lädt die zu `pdfium-render` passende Version (8179), prüft die SHA-256-Prüfsumme und legt sie in `.pdfium/` ab:

```powershell
.\tools\fetch-pdfium.ps1
```

Tests des PDFium-Backends brauchen die Bibliothek und laufen daher nur auf Anforderung:

```powershell
cargo test --workspace -- --include-ignored
```

Synthetische Test-PDFs erzeugen und messen (immer im Release-Build):

```powershell
cargo run --release -p render-spike -- gen target/spike/synthetic
```

```powershell
cargo run --release -p render-spike -- run target/spike/synthetic corpus
```

Das Ergebnis landet als Tabelle in `target/spike/results.md`, dazu je Datei ein Bild der ersten Seite zur Sichtprüfung.

Mit `--backend hayro` (optional `--raster-threads 4`) misst das Werkzeug hayro statt PDFium; `--tile 1024` ändert die Größe der Render-Aufrufe. `render-spike diff <ordner-a> <ordner-b>` vergleicht die Seitenbilder zweier Läufe. Ergebnisse: [docs/spike-pdfium.md](docs/spike-pdfium.md), [docs/spike-hayro.md](docs/spike-hayro.md), Darstellungstreue auf dem Corpus: [docs/spike-treue.md](docs/spike-treue.md).

## Nächste Schritte

Gewählt sind hayro als Renderer und Slint als Oberfläche ([Lizenzprüfung](docs/lizenz-slint.md)). Die Schritte bis zum Viewer 0.1 und ihre Abhängigkeiten stehen in [docs/fahrplan.md](docs/fahrplan.md).

## Lizenz

MIT oder Apache-2.0, nach Wahl.

Was von anderen im Programm steckt, zeigt Blatt unter „About Blatt“ → „Licenses“. Nach jeder Änderung an einer Abhängigkeit sind die Listen neu zu schreiben, siehe [docs/lizenzen.md](docs/lizenzen.md):

```powershell
cargo run -p licenses
```
