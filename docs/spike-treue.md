# Renderer-Spike: Darstellungstreue von hayro im Vergleich mit PDFium

Stand 21.12.2026 · hayro 0.10.0 gegen PDFium 8179 · Release-Build · AMD Ryzen 5 2600X (6 Kerne), Windows 11 · Corpus aus 100 PDFs

Vorarbeit: [spike-hayro.md](spike-hayro.md) (Geschwindigkeit, Architektur), [spike-pdfium.md](spike-pdfium.md)

## Ergebnis in Kürze

- **Empfehlung: bei hayro bleiben.** PDFium bleibt hinter dem `Renderer`-Trait als Vergleichswerkzeug für Entwicklung und Tests, wird aber nicht ausgeliefert.
- **Alltagsdokumente sehen gleich aus.** Steuerformulare, Behördenberichte, arXiv-Artikel, Buchscans und der 1.298-seitige US-Haushaltsanhang zeigen keine sichtbaren Unterschiede. Was die Pixelzählung dort meldet, sind Kantenglättung und Glyphenrasterung.
- **hayro ist robuster.** Keiner der beiden Renderer stürzt ab, hängt oder löst einen Panic aus. hayro öffnet aber 95 der 100 Dateien vollständig, PDFium 93. Drei kaputte Dateien öffnet nur hayro, eine verschlüsselte nur PDFium.
- **Echte Lücken bei hayro betreffen Transparenz.** Nicht isolierte Transparenzgruppen werden wie isolierte behandelt, Knockout fehlt, und bei `B`/`b` mit Alpha wird die Kontur über die eigene Füllung gelegt. Upstream gibt es dazu einen offenen PR (#1395) und ein offenes Issue (#1585).
- **PDFium liegt in vier Fällen falsch, hayro richtig:** CalRGB-Bilder, die Blend-Modi ColorDodge und ColorBurn nach PDF 2.0, eine verschachtelte Knockout-Gruppe sowie die Schriftgröße über `gs`.
- **Nicht eingebettete CJK-Schriften fehlen in hayro ganz.** Das ist kein Fehler von hayro: Ohne eigenen Font-Resolver bringt hayro nur die 14 Standardschriften mit. Ein Resolver mit Systemschriften gehört in `blatt-render-hayro`.

## Methode

### Corpus

100 Dateien mit eindeutiger Lizenz, zusammen 114 MB. Liste, Quellen und Lizenzen stehen in [corpus/README.md](../corpus/README.md). `tools/fetch-corpus.ps1` lädt sie und prüft die SHA-256-Prüfsummen.

| Kategorie | Dateien | Beispiele |
|---|---:|---|
| Transparenz | 19 | Knockout- und nicht isolierte Gruppen aus pdf.js, Blend-Modi der PDF Association |
| Schriften | 20 | Type1, TrueType, CFF, CID, Type3, Standard-14 ohne Einbettung, vertikaler CJK-Text |
| Scans | 12 | 5 Buchscans des Internet Archive (Wikimedia Commons), CCITT, JBIG2, JPEG 2000 |
| Formulare | 10 | IRS 1040 und W-4 (AcroForm), Widgets, 3 XFA-Formulare |
| Verschlüsselung | 8 | RC4 40 und 128 Bit, AES-128, AES-256, Benutzerpasswort, nur Anhänge verschlüsselt |
| große Dateien | 4 | US-Haushaltsanhang 2025 (1.298 Seiten, 15 MB), IRS Publication 17, 17-MB-Scan |
| kaputte Dateien | 15 | Xref-Schleife, beschädigte Streams, unbekannte Filter, 4 lokal abgeleitete Dateien: abgeschnitten oder mit verschobener Xref |
| Referenz | 12 | arXiv-Artikel (CC BY), pdf.js-Dokumente, PDF-2.0-Beispiele |

Der Corpus enthält bewusst viele gezielte Testdateien aus pdf.js, qpdf und der PDF Association. Diese prüfen Randfälle, deshalb sind die Abweichungen überrepräsentiert. Echte Dokumente machen etwa ein Fünftel des Corpus aus.

### Ablauf

```powershell
cargo run --release -p render-spike -- run --isolate --backend pdfium --tile page --pages 5 --out target/treue/pdfium corpus
```

```powershell
cargo run --release -p render-spike -- run --isolate --backend hayro --tile page --pages 5 --out target/treue/hayro corpus
```

```powershell
cargo run --release -p render-spike -- diff --out target/treue/diff --report target/treue/report.md --sources corpus/sources.tsv target/treue/pdfium target/treue/hayro
```

Gerendert werden die ersten fünf Seiten jeder Datei als ganze Seite bei Zoom 1,5 (108 dpi). Das ergibt 192 Seitenpaare. Dafür wurde `render-spike` erweitert:

- **`--isolate`** startet für jede Datei einen eigenen Prozess mit Zeitlimit (`--timeout`, Standard 120 s). Jede Datei bekommt ein Ergebnis: ok, teilweise (spätere Seite fehlgeschlagen), Fehler, Panic, Absturz (Prozess beendet, etwa durch eine Zugriffsverletzung in PDFium) oder Hänger. Ein Panic im Worker-Thread eines Backends wird über einen Panic-Hook als Panic erkannt, nicht als verlorener Worker. Die Ergebnisse landen in `status.tsv`.
- **Fehler pro Seite**: Scheitert eine spätere Seite, zählen die gelungenen Seiten trotzdem für den Vergleich. Jede gerenderte Seite wird gespeichert.
- **`diff`** berechnet pro Seite neben der mittleren Abweichung drei Anteile:
  - *sichtbar*: ein Kanal weicht um mehr als 32/255 ab.
  - *tolerant*: Das Pixel liegt um mehr als 32 außerhalb des Farbbereichs der 3×3-Nachbarschaft im anderen Bild. Damit fallen um ein Pixel verschobene und anders geglättete Kanten weg.
  - *flächig*: tolerante Pixel, deren ganze 3×3-Nachbarschaft ebenfalls tolerant abweicht. Unterschiedlich gerasterte Glyphen hinterlassen nur dünne Säume. Fehlende Flächen, falsche Farben und ersetzte Schriften bleiben stehen.
- Daraus folgen die Klassen *gleich* (tolerant unter 0,01 %), *klein* (flächig unter 0,05 %) und *groß*. Der Bericht sortiert die Seiten absteigend und gruppiert sie nach Kategorie, wenn `--sources` angegeben ist. Für jede Seite ab *klein* schreibt `diff` ein Bild mit PDFium, hayro und der Differenzmaske nebeneinander.

Alle 13 Seiten der Klasse *groß* und Stichproben aus *klein* wurden von Hand angesehen. Wo die Testdatei ein erwartetes Ergebnis beschreibt oder die Spezifikation eindeutig ist, steht unten, welcher Renderer recht hat.

## Ergebnisse

### Robustheit

| Ergebnis | PDFium | hayro |
|---|---:|---:|
| ok | 93 | 95 |
| teilweise | 1 | 0 |
| Fehler | 6 | 5 |
| Panic | 0 | 0 |
| Absturz | 0 | 0 |
| Hänger | 0 | 0 |

Dateien, bei denen mindestens ein Renderer scheitert:

| Datei | PDFium | hayro | Bewertung |
|---|---|---|---|
| derived-p17-truncated (auf 70 % abgeschnitten) | Fehler | öffnet, meldet aber 3.120 statt 142 Seiten; Seite 1 stimmt, ab Seite 2 leer | hayro besser, Seitenzahl falsch |
| qpdf-bad-content | Fehler | ok | hayro besser |
| pdfjs-Pages-tree-refs | Seite 2 scheitert | ok | hayro besser |
| pdfjs-encrypted-attachment (AES-256, nur Anhänge verschlüsselt) | ok | Fehler „invalid PDF“ | **Fehler in hayro** |
| derived-tracemonkey-truncated (auf 50 % abgeschnitten) | Fehler | Fehler | beide |
| qpdf-issue-101, qpdf-issue-146 | Fehler | Fehler | beide, stark beschädigt |
| qpdf-rc4-128-user-password | Passwortfehler | Entschlüsselungsfehler | erwartet, die API kennt noch kein Passwort |

Die Dateien mit verschobener Xref öffnen beide fehlerfrei. Dass PDFium abgeschnittene Dateien ablehnt, überrascht, weil PDFium die Xref normalerweise neu aufbaut. Ob das am Laden über einen eigenen Reader (`FPDF_LoadCustomDocument`) liegt, ist nicht geprüft.

### Übereinstimmung nach Kategorie

| Kategorie | Dateien verglichen | Seiten | gleich | klein | groß |
|---|---:|---:|---:|---:|---:|
| Transparenz | 19 | 21 | 10 | 4 | 7 |
| Schriften | 20 | 26 | 5 | 18 | 3 |
| Scans | 12 | 32 | 8 | 24 | 0 |
| Formulare | 10 | 15 | 4 | 11 | 0 |
| Verschlüsselung | 6 | 27 | 27 | 0 | 0 |
| große Dateien | 4 | 20 | 3 | 17 | 0 |
| kaputte Dateien | 10 | 19 | 8 | 10 | 1 |
| Referenz | 12 | 32 | 4 | 26 | 2 |
| **Summe** | **93** | **192** | **69** | **110** | **13** |

*Klein* ist bei Textseiten der Normalfall: Bis zu 12 % der Pixel weichen sichtbar ab, bis zu 3,5 % tolerant, flächig aber fast nichts. Die Stichproben zeigen identischen Text mit etwas anderer Strichstärke und Glättung. Das gilt für eingebettete TrueType-, CFF- und Type1-Schriften, die Steuerformulare, arXiv-Artikel und alle Buchscans. Bitmap-Glyphen in Type3-Schriften (`perf_text_type3_bitmap`) zeichnet hayro weicher, weil es Bildmasken interpoliert.

### Abweichungen nach Ursache

**Fehler oder fehlende Funktion in hayro**

| Befund | Dateien | Upstream |
|---|---|---|
| Nicht isolierte Gruppen werden wie isolierte gerendert. Ein Blend-Modus innerhalb der Gruppe mischt dann nicht mit dem Hintergrund der Seite: Cyan statt Grün, verdeckter Text statt sichtbarem Text. | knockout_blend_multiply, nonisolated_blend_smask | PR #1395 „Support knockout groups“ offen. Seit #1807 werden die Flags an vello_cpu durchgereicht, umgesetzt sind sie dort noch nicht. Blatt zeichnet `nonisolated_blend_smask` seit dem 1. Januar 2027 mit einer eigenen Kopie richtig, siehe [vendor/README.md](../vendor/README.md#hayro). |
| Knockout fehlt. In der getesteten Datei rendert PDFium es ebenfalls falsch, deshalb zeigt der Vergleich keinen Unterschied. | knockout_isolated_overlap | PR #1395 |
| `B`/`b` mit Alpha legt die Kontur über die eigene Füllung. Die Spezifikation verlangt, beides wie eine Knockout-Gruppe zu behandeln. | SelfIntersecting-Transparency, alphatrans | Issue #1585 offen |
| AES-256-Datei mit `StmF`/`StrF` = Identity, bei der nur eingebettete Dateien verschlüsselt sind (`EFF`), lässt sich nicht öffnen. | pdfjs-encrypted-attachment | kein Issue gefunden; #1910 und #1911 (Identity-Filter) sind in 0.10.0 bereits enthalten |
| Die Reparatur einer abgeschnittenen Datei liefert 3.120 Seiten statt höchstens 142, ab Seite 2 leer. | derived-p17-truncated | kein passendes Issue; verwandt sind #1746 und #1893 zur Xref-Reparatur |
| Ein Zeichen einer nicht eingebetteten Type1-Schrift, das nur über `ToUnicode` auflösbar ist, fehlt. | nonembedded_type1_tounicode | kein genau passendes Issue; verwandt ist PR #1987 |

**Integration in Blatt**

| Befund | Dateien | Folge |
|---|---|---|
| Nicht eingebettete CJK-Schriften werden gar nicht gezeichnet. Von der vertikalen Testseite bleibt nur die lateinische Überschrift. | VerticalText | `InterpreterSettings::default()` löst nur die 14 Standardschriften auf. `blatt-render-hayro` braucht einen `font_resolver`, der Systemschriften sucht. Das gleiche Problem trifft nicht eingebettete Schriften generell: Statt Arial oder Times New Roman nimmt hayro eine eingebaute Ersatzschrift mit ähnlicher Laufweite. |

**Schriftersatz**

Nicht eingebettete Schriften ersetzen beide Renderer unterschiedlich: PDFium nimmt Windows-Systemschriften, hayro eigene eingebaute Schriften. Die Laufweite stimmt, die Glyphenformen unterscheiden sich (OverlappingGlyphClipping, pattern_text_non_embedded_font, standard_fonts). Keiner ist hier falsch, beide sind Näherungen.

**Spezifikation unklar oder Absicht**

| Befund | Dateien | Bewertung |
|---|---|---|
| Type3-Glyphen mit `d1` (ohne eigene Farbe), die mit `S` gezeichnet werden | Type3WordSpacing | hayro nimmt dafür die Konturfarbe des Textzustands, PDFium färbt den ganzen Glyph in der Füllfarbe. hayro hat das mit PR #1886 bewusst so umgesetzt; die Spezifikation lässt beides zu. |
| Beschädigtes Inline-Bild | qpdf-damaged-inline-image | PDFium zeichnet ein schwarzes Rechteck, hayro dekodiert verfälschte Bilddaten. Eine richtige Darstellung gibt es hier nicht. |

**Eigenheit oder Fehler von PDFium**

| Befund | Dateien | Bewertung |
|---|---|---|
| CalRGB-Bilder werden wie DeviceRGB dargestellt | pdf20-image-bpc | Die Datei verlangt Rot, PDFium zeigt Orange. hayro ist richtig. |
| ColorDodge und ColorBurn im Grenzfall | ColorDodge, ColorBurn | PDFium rechnet nach PDF 1.7, hayro nach PDF 2.0. Die Testdatei beschreibt die Änderung. hayro folgt der aktuellen Norm. |
| Nicht isolierte Gruppe in einer Knockout-Gruppe | knockout_inner_backdrop | PDFium mischt mit dem Blau des Hintergrunds statt mit dem Anfangshintergrund der Knockout-Gruppe. hayro ist hier richtig, allerdings eher zufällig, weil es die innere Gruppe als isoliert behandelt. |
| Negative Schriftgröße über `gs /Font` | NegativeFontSize | PDFium setzt die Zeile breiter als dieselbe Zeile mit `Tf`. hayro rendert beide gleich, wie es sein soll. |
| Combobox ohne Erscheinungsbild | annotation-choice-widget | PDFium zeichnet über sein Formularmodul einen eigenen Pfeil, hayro nur das gespeicherte Erscheinungsbild. Für einen Viewer ist beides vertretbar. |

### Geschwindigkeit als Nebenbefund

Beide Läufe liefen nacheinander, auf dem Rechner bauten aber andere Sitzungen. Die Zahlen sind deshalb nur grob. Erste Seite (Öffnen plus ganze Seite, Zoom 1,5), Median über die 93 Dateien, die beide öffnen: PDFium 18,6 ms, hayro 10,3 ms. hayro ist bei 31 Dateien mehr als doppelt so schnell, bei 5 mehr als doppelt so langsam. Die 5 sind Soft-Mask- und Gruppenstapel, Type3-Bitmap-Text, CMYK-JPEG und vertikaler Text. Der Ausreißer nach oben ist bei hayro `perf_transparency_group_stacks` mit 345 ms, bei PDFium der Scan des Ladies' Home Journal mit 490 ms. Der Prozess pro Datei kostet bei beiden ein paar Millisekunden und ist in den Zeiten nicht enthalten.

## Empfehlung: bei hayro bleiben

Begründung:

1. **Die Darstellung reicht für einen Reader.** Auf echten Dokumenten gibt es keine sichtbaren Unterschiede. Die Lücken von hayro liegen bei Transparenzgruppen und `B`/`b` mit Alpha. Das kommt in Dateien aus Illustrator oder InDesign vor, in Büro- und Behördendokumenten kaum. Upstream wird an beidem gearbeitet.
2. **Ein Rückfall auf PDFium würde kaum greifen.** hayro rendert in diesen Fällen falsch, meldet aber keinen Fehler. Den Rückfall müsste man also über das bloße Vorkommen von Gruppen auslösen, und dann sähen viele Seiten mit PDFium anders aus als mit hayro. Bei Dateien, die gar nicht öffnen, hilft PDFium im Corpus einmal, hayro dagegen dreimal.
3. **PDFium ist nicht die bessere Referenz.** Es liegt in vier Fällen falsch, in denen hayro richtig ist, und scheitert an einer Knockout-Gruppe genauso.
4. **Die Ziele aus dem Konzept bleiben erreichbar:** keine DLL, parallel ohne Prozess-Pool, Rust ohne `unsafe` beim Parsen fremder Dateien. Im Corpus gab es bei keinem Renderer einen Absturz, Hänger oder Panic.

Folgearbeiten:

- `blatt-render-hayro` bekommt einen `font_resolver`, der Systemschriften sucht: CJK-Schriften sowie Arial, Times New Roman und Courier für nicht eingebettete Schriften. Das ist die größte sichtbare Lücke und liegt bei uns.
- Upstream-Issues für zwei Befunde anlegen, sofern sie noch fehlen: verschlüsselte Anhänge mit Identity-Filter und die Seitenzahl nach der Reparatur abgeschnittener Dateien.
- PR #1395 (Knockout und nicht isolierte Gruppen) und Issue #1585 (`B`/`b`) verfolgen und mit der nächsten hayro-Version den Vergleich wiederholen. Die Befehle oben reichen dafür.
- `blatt-render-pdfium` bleibt als Vergleichsbackend im Workspace, wird aber nicht ausgeliefert.
