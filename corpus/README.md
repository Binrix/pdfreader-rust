# Testkorpus

100 frei lizenzierte PDF-Dateien (rund 114 MB) für Vergleichsbilder, Robustheitstests und Benchmarks. Die PDFs selbst sind per `.gitignore` ausgeschlossen. Eingecheckt ist nur die Liste `sources.tsv`, aus der `tools/fetch-corpus.ps1` den Corpus aufbaut:

```powershell
powershell -ExecutionPolicy Bypass -File tools\fetch-corpus.ps1
```

Das Skript lädt fehlende Dateien, prüft jede gegen ihre SHA-256-Prüfsumme und bricht bei einer Abweichung ab. Mit `-Category scan` holt es nur eine Kategorie.

## Aufbau von `sources.tsv`

Tabulatorgetrennt, eine Datei pro Zeile: Name, Kategorie, Lizenz, SHA-256, Quelle. Die Quelle ist eine URL oder eine lokale Ableitung aus einer anderen Zeile:

- `truncate:<name>:<prozent>` schneidet die Datei ab, wie bei einem abgebrochenen Download.
- `shift:<name>:<bytes>` fügt nach der Kopfzeile Leerzeichen ein, sodass alle Xref-Offsets zu früh zeigen.

Abgeleitete Dateien stehen unter der Lizenz ihrer Quelle.

## Kategorien

| Kategorie | Dateien | Inhalt |
|---|---:|---|
| transparency | 19 | Knockout-, isolierte und nicht isolierte Gruppen, Soft Masks, Blend-Modi |
| font | 20 | Type1, TrueType, CFF, CID, Type3, nicht eingebettete Standard- und CJK-Schriften, vertikaler Text |
| scan | 12 | Buchscans des Internet Archive, CCITT, JBIG2, JPEG 2000, CMYK-JPEG |
| form | 10 | AcroForm (IRS-Formulare, Widgets), XFA |
| encryption | 8 | RC4 40/128 Bit, AES-128, AES-256, eine Datei mit Benutzerpasswort, verschlüsselte Anhänge |
| large | 4 | Haushaltsanhang der USA mit 1.298 Seiten, IRS-Publikationen, 17-MB-Scan |
| broken | 15 | fehlerhafte Xref, Xref-Schleifen, beschädigte Streams, unbekannte Filter, abgeschnittene und verschobene Dateien |
| reference | 12 | echte Dokumente (arXiv, pdf.js), PDF 2.0, Zeichenkanten-Tests |

## Quellen und Lizenzen

| Präfix | Quelle | Lizenz |
|---|---|---|
| `pdfjs-` | Testdateien im Repository von pdf.js, fester Commit | Apache-2.0 |
| `qpdf-` | Testdateien im Repository von qpdf, fester Commit | Apache-2.0 |
| `pdfdiff-` | PDF Association, `pdf-differences`, fester Commit | Apache-2.0 |
| `pdf20-` | PDF Association, `pdf20examples`, fester Commit | CC BY-SA 4.0 |
| `irs-`, `govinfo-` | US-Bundesbehörden (IRS, GPO) | Public Domain (Werk der US-Regierung) |
| `commons-` | Wikimedia Commons, Scans des Internet Archive | Public Domain laut Commons |
| `arxiv-` | arXiv, feste Version | CC BY 4.0 |

Aufgenommen wurde nur, was eine eindeutige Lizenz hat. Bei pdf.js gilt die Lizenz des Repositorys. Testdateien, die pdf.js nur verlinkt statt selbst enthält, fehlen deshalb.

arXiv erzeugt PDFs gelegentlich neu. Meldet das Skript für eine `arxiv-`-Datei eine abweichende Prüfsumme, ist meist die Datei neu erzeugt worden, nicht beschädigt.

## Neue Dateien aufnehmen

Zeile mit `-` als Prüfsumme in `sources.tsv` eintragen und das Skript mit `-PrintHashes` aufrufen. Es lädt die Datei und gibt die Prüfsumme aus, die dann statt `-` eingetragen wird.
