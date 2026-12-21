# Testkorpus

Echte PDF-Dateien für Benchmarks, Vergleichsbilder und Fuzzing. Ziel: 50 bis 100 Dateien.

Gemischt aus:

- Scans (große Bilder, JBIG2, CCITT)
- Formularen (AcroForm, XFA zum Erkennen)
- sehr großen Dateien (über 1 000 Seiten)
- Dateien mit inkrementellen Updates und Signaturen
- absichtlich kaputten Dateien (fehlende Xref, abgeschnittenes Ende)
- PDF 1.4 bis 2.0, eingebettete und fehlende Schriften

PDFs in diesem Ordner werden von Git ignoriert, damit nichts mit unklarer Lizenz ins Repository gerät. Frei lizenzierte Dateien gezielt mit `git add -f corpus/datei.pdf` aufnehmen und Herkunft und Lizenz in `SOURCES.md` notieren.
