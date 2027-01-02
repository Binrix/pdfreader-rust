# Blatt

Ein schneller PDF-Reader in Rust mit nacktem Kern: lesen, bearbeiten, speichern.
Alles Weitere kommt über Erweiterungen. „Blatt“ ist ein Arbeitstitel.

Konzept und klickbarer Prototyp der Oberfläche: [docs/konzept.html](docs/konzept.html)

## Aufbau

| Crate | Aufgabe |
|---|---|
| `blatt-pdf` | PDF-Kern: liest vorhandene Markierungen, Notizen, Kommentare und Formulare, füllt Formulare aus und schreibt Änderungen in PDFs, angehängt oder die ganze Datei neu. Liest über hayro-syntax. Ohne Oberfläche. |
| `blatt-crypt` | Verschlüsselung von PDFs nach ISO 32000-2: vom Passwort zum Schlüssel der Datei, und was womit verschlüsselt wird. Alle Verfahren kommen aus RustCrypto, keines ist selbst geschrieben. |
| `blatt-file` | Eine PDF-Datei im Speicher mit ihrem Passwort. Alles, was ein Dokument öffnet, nimmt sie entgegen. |
| `blatt-render` | `Renderer`-Trait, Kachelraster, Abbruch und Prioritäten. Das Backend (PDFium oder hayro) ist austauschbar. |
| `blatt-render-pdfium` | PDFium-Backend: ein Worker-Thread besitzt Bibliothek und Dokumente, Aufrufe laufen als Nachrichten. |
| `blatt-render-hayro` | hayro-Backend (reines Rust): ein Worker-Thread pro Dokument, optional mehrere Raster-Threads pro Seite. Zeichnet auch Notizen und Markierungen, die kein eigenes Bild haben. |
| `blatt-view` | Viewer-Kern ohne Oberfläche: Seitenlayout, Kachel-Cache mit Speicherbudget, Planer und Ersatzkacheln beim Zoom. |
| `blatt-text` | Text mit Positionen, Suche, Gliederung, Seitenbeschriftungen, Links und was ein Dokument verbietet. |
| `blatt-doc` | Dokumentzustand aus Seiten, Anmerkungen und ausgefüllten Feldern: jede Änderung ist ein `Command`, dazu Undo/Redo und Speicherstand. |
| `blatt-save` | Ersetzt eine Datei in einem Schritt, damit ein abgebrochenes Speichern die alte heil lässt, und merkt fremde Änderungen. |
| `blatt-api` | Erweiterungs-API: `Extension`, `Host`, `Manifest`, Rechte, API-Version. |
| `blatt-plugin-host` | Installiert Erweiterungen, prüft die API-Version, verteilt Befehle und Ereignisse. |
| `blatt-dialog` | Dialoge von Windows zum Öffnen und Speichern, die die gewählte Datei ohne Wartezeit melden. |
| `blatt-print` | Drucken: Einpassen auf das Papier, Seiten in Druckauflösung, Druckdialog und Drucker von Windows. `unsafe` steht nur hier, in `blatt-dialog`, in `blatt-save` und im Pixeltest. |
| `blatt-testkit` | Nur für Tests: kleine Test-PDFs, verschlüsselte aus `tools/make-locked-pdfs.ps1`, zufällige Schäden und gemeinsame Prüfungen für jeden `Renderer`. |
| `blatt-app` | Die Anwendung (Binary `blatt`): Slint-Fenster mit Öffnen, Scrollen, Blättern, Einzel- und Doppelseite, Zoom, Suche mit Trefferliste, Gliederung, Miniaturen, Links, Kopieren von Text, zuletzt geöffneten Dateien, Passwortabfrage und Drucken (unter Windows), Lesen von Notizen und Kommentaren, Ausfüllen von Formularen, dazu Seiten drehen, löschen und verschieben, Text markieren, Notizen schreiben, rückgängig machen und speichern. |

Abhängigkeiten zeigen nur nach unten, Erweiterungen sehen ausschließlich `blatt-api`.
Heute nutzt `blatt-app` alle davon bis auf `blatt-render-pdfium`, `blatt-api` und `blatt-plugin-host`; `blatt-dialog` und `blatt-print` nur unter Windows, `blatt-testkit` nur in den Tests. Erweiterungen sind noch nicht angebunden.

Test-PDFs für Benchmarks und Fuzzing gehören nach [corpus/](corpus/README.md). Sie werden nicht eingecheckt; `.\tools\fetch-corpus.ps1` lädt 100 frei lizenzierte Dateien (114 MB) und prüft ihre Prüfsummen.

Die Prototypen aus der Vorbereitung sind entfernt und liegen in der Git-Historie. Ihre Ergebnisse stehen in den Dokumenten: Vergleich von Slint und iced ([docs/spike-gui.md](docs/spike-gui.md)), Kacheln, Nachrendern und Zoom unter Last ([docs/spike-gui-2.md](docs/spike-gui-2.md)), Startzeit und Nachschärfen ([docs/spike-gui-3.md](docs/spike-gui-3.md)).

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

Bedienung, Aufbau und Messwerte der App: [docs/oberflaeche.md](docs/oberflaeche.md), Suche und Seitenleiste: [docs/suche-seitenleiste.md](docs/suche-seitenleiste.md), Trefferliste: [docs/trefferliste.md](docs/trefferliste.md), Einzel- und Doppelseite: [docs/seitenanordnung.md](docs/seitenanordnung.md), Text auswählen und kopieren: [docs/textauswahl.md](docs/textauswahl.md), Links: [docs/links.md](docs/links.md), zuletzt geöffnete Dateien: [docs/zuletzt-geoeffnet.md](docs/zuletzt-geoeffnet.md), Drucken: [docs/drucken.md](docs/drucken.md), Dateien mit Passwort: [docs/passwort.md](docs/passwort.md), Seiten drehen und speichern: [docs/drehen-speichern.md](docs/drehen-speichern.md), Seiten löschen und verschieben: [docs/seiten-loeschen.md](docs/seiten-loeschen.md), Text markieren: [docs/text-markieren.md](docs/text-markieren.md), Notizen und Kommentare: [docs/notizen.md](docs/notizen.md), Formulare ausfüllen: [docs/formulare.md](docs/formulare.md), geschützte Dateien ändern: [docs/verschluesselt-speichern.md](docs/verschluesselt-speichern.md)

Wie Blatt PDFs schreibt, und wie sich das am Korpus prüfen lässt: [docs/pdf-schreiben.md](docs/pdf-schreiben.md)

Der Pixeltest vergleicht jedes gezeichnete Bild mit dem, was der Viewer-Kern verlangt. Er öffnet dreimal nacheinander ein Fenster, dauert zusammen etwa fünf Minuten und läuft nur auf Anforderung:

```powershell
cargo test --release -p blatt-app --features pixel-check --test pixels -- --ignored
```

## Fertige Programme

Nach jedem Push baut GitHub Blatt für Windows, Linux und macOS. Wo die Dateien liegen und wie man sie auf dem Mac öffnet, steht in [docs/pipeline.md](docs/pipeline.md).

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

Gewählt sind hayro als Renderer und Slint als Oberfläche ([Lizenzprüfung](docs/lizenz-slint.md)). Der Viewer 0.1 ist fertig. Gerade lernt Blatt das Bearbeiten ([Plan](docs/bearbeiten.md)), Seiten drehen, löschen, verschieben, Text markieren, Notizen schreiben, Formulare ausfüllen und speichern geht schon; alle Schritte und ihre Abhängigkeiten stehen in [docs/fahrplan.md](docs/fahrplan.md).

## Lizenz

MIT oder Apache-2.0, nach Wahl.

Was von anderen im Programm steckt, zeigt Blatt unter „About Blatt“ → „Licenses“. Nach jeder Änderung an einer Abhängigkeit sind die Listen neu zu schreiben, siehe [docs/lizenzen.md](docs/lizenzen.md):

```powershell
cargo run -p licenses
```
