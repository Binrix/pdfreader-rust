# Text-Spike: Text, Suche und Gliederung mit hayro

Stand 21.12.2026 · hayro-interpret und hayro-syntax 0.10.0 · Release-Build · AMD Ryzen 5 2600X (6 Kerne, 12 Threads), 16 GB RAM, Windows 11

Schritt 5 aus dem [Fahrplan](fahrplan.md). Renderer-Vergleich: [spike-hayro.md](spike-hayro.md)

## Ergebnis in Kürze

- **hayro liefert die Glyphen, aber keine Navigation.** Über ein eigenes `Device` bekommt man jede Glyphe mit Unicode (ToUnicode, Encodings, CMaps), Lage, Breite und Schreibrichtung. Gliederung, Named Destinations, Seitenbeschriftungen und Links kennt hayro nicht. Sie lassen sich aber mit wenig Code über die Objektschicht von hayro-syntax lesen.
- **Neue Crate `blatt-text`.** Sie enthält den Text pro Seite mit Läufen, Wörtern und Zeilen, dazu Suche, Gliederung mit Zielen, Named Destinations, Seitenbeschriftungen und Links. Alle Ergebnisse sind eigene Daten ohne Lebenszeiten. Sie hängt nicht am `Renderer`-Trait, der Renderer bleibt also austauschbar.
- **Schnell genug für Suche über ganze Dokumente.** Eine Textseite mit 3.500 Zeichen braucht 2,3 ms, echte Seiten 2–9 ms. Auf 12 Threads sinkt das auf 0,3–1,6 ms pro Seite. Die 1.298 Seiten des US-Haushaltsanhangs sind in 0,7 s durchsucht, die 5.000 synthetischen Seiten in 1,6 s. Gruppierung und Suche kosten zusammen weniger als 10 % davon.
- **Robust auf dem Corpus.** Von 122 Corpus-Dateien öffnet `blatt-text` 116. Abgelehnt werden zwei Dateien mit Benutzerpasswort und vier, die hayro als ungültig einstuft. Beim Lesen der übrigen gab es keinen Seitenfehler und keine Panic.
- **Lücken:** Die Boxen nutzen feste Ober- und Unterlängen. Die Lesereihenfolge folgt dem Inhaltsstrom. Arabisch und Hebräisch stehen in visueller Reihenfolge, und die Groß-/Kleinschreibung wird nur einfach gefaltet. Type3-Schriften ohne ToUnicode liefern keinen Text.

## Was hayro bietet

| Bedarf | hayro 0.10 | Umsetzung in `blatt-text` |
|---|---|---|
| Glyphen mit Unicode | `Device::draw_glyph_run` liefert `GlyphRun` mit `PositionedGlyph`. `as_unicode()` nutzt ToUnicode, Glyphnamen der Encodings und eingebettete CMaps. Die Doku nennt das „experimentell“. | eigenes Device, das nur Text sammelt; Ligaturen (ﬁ, ﬂ, …) werden aufgelöst |
| Position | Transformation pro Glyphe (`props.transform * glyph.transform()`), 1000 Einheiten pro em | Kontext mit `page.initial_transform(true)`, dadurch Seitenkoordinaten wie bei den Kacheln |
| Schriftgröße, Richtung | nur indirekt über die Transformation; `writing_mode()` für vertikale Schriften | Länge des em-Vektors, Einheitsvektor der Leserichtung pro Lauf |
| Glyphbreite | `advance_width()` für Type1, TrueType, Type0 und Type3 | Breite der Box |
| Ober-/Unterlänge | nicht erreichbar | fest 0,8 und 0,2 em |
| Unsichtbarer Text (`3 Tr`, OCR-Schicht) | wird als `DrawMode::Invisible` gemeldet | bleibt durchsuchbar, `TextRun::visible = false` |
| Marked Content (Tagged PDF) | `begin_marked_content(tag, properties)` | noch ungenutzt |
| Gliederung, Named Destinations, Seitenbeschriftungen, Links | fehlt; Annotationen werden nur gezeichnet | eigene Lesung über `XRef::get`, `Dict`, `Array` aus hayro-syntax |
| Text-Strings (PDFDocEncoding, UTF-16) | fehlt; `Metadata` liefert Rohbytes | eigene Dekodierung |
| Wörter, Zeilen, Suche | fehlt | eigene Gruppierung und Suche |

hayros Doku nennt `extract_html` als Beispiel für die Unicode-Extraktion, Text-Extraktion selbst ist kein erklärtes Ziel. Die Schnittstelle ist trotzdem gut: Glyphen kommen in Läufen pro Textoperator. Bilder werden nur dekodiert, wenn das Device sie anfordert, also kostet ein Text-Device auf Bildseiten fast nichts.

## Entscheidung: eigene Crate `blatt-text`

Geprüft wurden drei Orte:

- **`blatt-render-hayro`** scheidet aus. Die Crate ist ein Backend hinter dem `Renderer`-Trait. Würde man dort extrahieren, fielen Suche und Gliederung mit einem Wechsel zu PDFium weg. Außerdem kapselt sie alles in einem Worker-Thread pro Dokument, der nur Kacheln liefert.
- **`blatt-pdf`** ist laut Fahrplan der Ort für das eigene Objektmodell und den Writer mit lopdf. Für Text braucht man aber einen Inhaltsinterpreter mit Schriftunterstützung (Encodings, CMaps, Breiten). Das ist hayro-interpret mit eingebetteten Ersatzschriften und CMaps (rund 500 KB). Im Parser-Kern hätte man damit zwei Parser und eine schwere Abhängigkeit.
- **Neue Crate `blatt-text`** (gewählt): Sie hängt nur an hayro-interpret, das hayro-syntax mitbringt. Rasterizer und vello_cpu sind nicht dabei. Die öffentlichen Typen sind eigene Daten, `Send + Sync`, ohne Lebenszeiten und ohne hayro-Typen. So können Oberfläche und Erweiterungen sie halten, an andere Threads geben oder später über `blatt-api` serialisieren. Gruppierung und Suche sind reines Rust ohne hayro und würden einen anderen Extraktor überleben.

Kosten der Trennung: Ein angezeigtes Dokument wird zweimal geparst, einmal im Renderer-Worker und einmal in `TextDocument`. Die Bytes werden über `Arc<[u8]>` geteilt. Das Öffnen kostet 0,1–15 ms (bei 1.300–5.000 Seiten am meisten), und Seiteninhalte werden erst bei Bedarf gelesen.

Gliederung, Seitenbeschriftungen und Links sind Dokumentstruktur und könnten später nach `blatt-pdf` wandern, wenn dort das Objektmodell steht. Die öffentlichen Typen (`OutlineItem`, `Destination`, `Link`) bleiben dabei gleich.

## Was gebaut ist

```text
TextDocument::open(Arc<[u8]>)
  .page_text(i) -> PageText              chars, runs, words, lines, text(), rects(), char_at(), find()
  .for_each_page_text(range, f)          teilt den Schrift-Cache, abbrechbar über ControlFlow
  .find_all(&SearchQuery)                bequem für Tests und kleine Dokumente
  .outline() -> Vec<OutlineItem>         Titel, Ziel, offen/zu, Kinder
  .named_destination(name)               für Links der Form datei.pdf#nameddest=…
  .page_labels() -> Option<Vec<String>>  i, ii, A-5, …
  .links(i) -> Vec<Link>                 Rechteck und Ziel
```

- **Koordinaten:** PDF-Punkte, Ursprung oben links auf der sichtbaren Seite (Crop-Box nach `/Rotate`), y nach unten. Das ist der Raum, den die Kacheln von `blatt-render` bei Zoom 1 abdecken. Markierungen müssen nur skaliert werden.
- **Zeichen:** Unicode-Zeichen, Box, Ursprung auf der Grundlinie, Vorschub und Lauf. Glyphen ohne Zuordnung werden zu U+FFFD, damit die Positionen erhalten bleiben; zeichnen sie nichts, gelten sie als Leerzeichen. Text mit Füllung und Kontur (`2 Tr`) kommt bei hayro zweimal an und wird einmal gezählt.
- **Wörter und Zeilen** werden in der Reihenfolge des Inhaltsstroms gebildet. Eine neue Zeile beginnt, wenn die Richtung um mehr als etwa 18° abweicht, die Grundlinie um mehr als 0,5 em springt oder der Text mehr als 1 em zurückläuft. Hoch- und tiefgestellte Zeichen bleiben dadurch in der Zeile. Wörter trennen Leerzeichen und Lücken über 0,12 em. TeX setzt Wortabstände in engen Blocksatzzeilen auf genau 0,2 em; mit der zuerst gewählten Schwelle von 0,2 em klebten in tracemonkey ganze Zeilen zusammen. Zwischen chinesischen und japanischen Zeichen wird nie an Lücken getrennt, weil Lücken dort Sperrsatz sind.
- **Suche:** Die Groß-/Kleinschreibung wird über `char::to_lowercase` gefaltet. Typografische Anführungszeichen und Bindestriche werden auf die getippten abgebildet. Leerraum in der Anfrage passt auf jeden Wort- oder Zeilenwechsel. Ein Trennstrich am Zeilenende ist optional, sodass „Silbentrennung“ und „Silben-trennung“ beide passen. CJK-Zeilen werden ohne Wechsel verbunden. Ein Treffer liefert den Zeichenbereich und ein Rechteck pro Zeile.
- **Ziele:** `/XYZ`, `/Fit`, `/FitH`, `/FitV`, `/FitR` und die `B`-Varianten werden umgerechnet in Seitenindex, Punkt für die obere linke Ecke der Ansicht und Zoom-Art. Ziele kommen als Array, als Name (`/Dests`) oder als String (Namensbaum), direkt oder über eine GoTo-Aktion. URI-Aktionen werden zu `Target::Uri`, andere Aktionen zu `Target::Action` mit ihrem Namen.
- **Robustheit:** Zyklen und Tiefe sind in Gliederung und Namensbäumen begrenzt (Tiefe 64, höchstens 100.000 Einträge). Defekte Einträge werden übersprungen. Panics von hayro werden pro Seite aufgefangen und als `Error::Interpret` gemeldet; danach wird der Schrift-Cache verworfen.

Tests: 18 Unit-Tests für Gruppierung, Suche, Text-Strings und Beschriftungen. Dazu 13 Integrationstests mit selbst erzeugten PDFs: Koordinaten mit Helvetica-Breiten, TJ-Lücken, unsichtbarer und doppelt gezeichneter Text, gedrehte Seite, Gliederung mit allen Zielarten, UTF-16-Titel und Schleife, Namensbaum, `/Dests`, Beschriftungen, Links, kaputte Datei und Extraktion auf zwei Threads.

## Messung

Release-Build, Median aus drei Läufen, Zeiten in ms. „1. Seite“ ist `page_text(0)` mit leerem Cache, also die Zeit bis zum ersten Treffer oder zur ersten Auswahl. „Ø Seite“ ist `for_each_page_text` über alle Seiten mit gemeinsamem Cache. „Gruppierung“ ist die darin enthaltene Bildung von Wörtern und Zeilen. „×12“ verteilt die Seiten auf 12 Threads. „Suche“ ist `PageText::find` für ein Wort. Parallel liefen in anderen Sitzungen Builds; Einzelwerte schwankten um bis zu 30 %.

Synthetische Dateien aus `render-spike gen` (Helvetica, 48 Zeilen à 12 Wörter):

| Datei | Seiten | Öffnen | 1. Seite | Ø Seite | Gruppierung | Ø Seite ×12 | Zeichen/Seite | Suche |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| text-1 | 1 | 0,1 | 2,7 | 2,4 | 0,11 | – | 3.449 | 0,07 |
| text-100 | 100 | 0,3 | 2,3 | 2,4 | 0,10 | 0,34 | 3.492 | 0,06 |
| text-5000 | 5.000 | 14,1 | 2,4 | 2,3 | 0,05 | 0,31 | 3.496 | 0,04 |

Echte Dateien aus dem Corpus von Schritt 1:

| Datei | Seiten | Öffnen | 1. Seite | Ø Seite | Gruppierung | Ø Seite ×12 | Zeichen/Seite | Suche |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| pdfjs-tracemonkey (LaTeX, Type1) | 14 | 0,2 | 5,3 | 4,2 | 0,12 | 1,6 | 4.960 | 0,07 |
| arxiv-maidr | 22 | 0,3 | 7,5 | 2,7 | 0,11 | 0,9 | 4.525 | 0,07 |
| irs-p17-2023 | 142 | 8,3 | 3,3 | 3,9 | 0,14 | 0,60 | 6.766 | 0,08 |
| irs-i1040gi-2023 | 114 | 13,8 | 3,0 | 3,1 | 0,08 | 0,66 | 4.584 | 0,05 |
| govinfo-budget-2025-appendix | 1.298 | 15,4 | 1,4 | 3,9 | 0,17 | 0,53 | 9.522 | 0,10 |
| commons-pocket-handbook-biography (Scan mit OCR) | 272 | 1,5 | 0,1 | 1,7 | 0,04 | 0,26 | 2.015 | 0,03 |
| commons-ladies-home-journal-1890 (Zeitung) | 24 | 0,6 | 5,5 | 8,9 | 0,41 | 1,5 | 14.002 | 0,27 |
| pdfjs-perf_text_cff | 1 | 0,0 | 6,2 | 6,0 | 0,28 | – | 10.963 | 0,14 |
| pdfjs-perf_structure_forms | 1 | 0,0 | 51,6 | 50,9 | 0,17 | – | 3.200 | 0,07 |

Navigation (Gliederung und Seitenbeschriftungen zusammen, inklusive Aufbau der Named Destinations):

| Datei | Gliederungseinträge | Zeit | Links gesamt | Beschriftungen |
|---|---:|---:|---:|---|
| irs-p17-2023 | 123 | 9,9 | 2.978 | ja |
| irs-i1040gi-2023 | 315 | 3,5 | 447 | – |
| arxiv-maidr | 39 | 0,9 | 206 | ja |
| govinfo-budget-2025-appendix | 37 | 0,2 | 39 | – |

### Was die Zahlen zeigen

- **Die Zeit steckt in hayros Interpreter.** Aufteilung für text-5000: 1,0 ms Interpretieren (gemessen mit einem leeren Device), 0,6 ms Unicode-Zuordnung in hayro (Glyphname → Unicode bei Standardschriften), 0,6 ms Boxen und Sammeln in `blatt-text`, 0,05 ms Gruppierung. Den gemeinsamen Cache nutzt man vor allem bei eingebetteten Schriften: Bei arxiv-maidr kostet die erste Seite 7,5 ms, eine Folgeseite 2,7 ms.
- **Parallel skaliert es gut**, weil `TextDocument` `Sync` ist und jeder Thread seinen eigenen Interpreter-Cache hat: 6,5–7× auf 6 Kernen bei Dokumenten mit über 100 Seiten. Bei kurzen Dokumenten ist der Gewinn kleiner (tracemonkey: 2,6×), weil jeder Thread die Schriften neu lädt. Eine Volltextsuche über 1.300 Seiten dauert unter einer Sekunde.
- **Die Suche selbst ist billig**, 0,03–0,3 ms pro Seite. Sie baut den Suchtext bei jedem Aufruf neu auf; ein Index lohnt erst bei wiederholter Suche.
- **Ausreißer sind Formular-XObjects**: `perf_structure_forms` braucht 51 ms für 800 kleine Formulare. Das ist wieder Interpreter-Zeit.
- **Speicher:** Ein Zeichen belegt 36 Byte. Eine dichte Seite mit 10.000 Zeichen braucht also rund 360 KB, alle 1.298 Seiten des Haushaltsanhangs zusammen rund 450 MB. Der Viewer darf `PageText` deshalb nicht für alle Seiten halten.

### Sichtprüfung

- tracemonkey, arxiv und die IRS-Hefte liefern lesbaren Fließtext in richtiger Reihenfolge, inklusive Trennstrichen, Sonderzeichen (∗, #, $) und E-Mail-Listen. Zweispaltiger LaTeX-Satz bleibt Spalte für Spalte, weil LaTeX so schreibt.
- Die Gliederung von irs-p17 (123 Einträge, drei Ebenen) und irs-i1040gi (315 Einträge) springt auf plausible Stellen. In arxiv-maidr hängt „4 The MAIDR System“ unter Kapitel 3. Das steht so in der Datei, der Fehler liegt also nicht beim Lesen.
- Vertikales Japanisch (pdfdiff-VerticalText) ergibt `縦書きのテスト` als ein Wort pro Spalte.

## Lücken

1. **Ober- und Unterlängen sind geschätzt** (0,8 und 0,2 em). Bei vertikalem Text, bei CJK und bei Schriften mit großen Unterlängen sind die Boxen ungenau. hayro gibt den FontDescriptor nicht heraus. Bei nicht eingebetteten Schriften streckt hayro die Ersatzschrift auf die PDF-Breiten; die Box nutzt die ungestreckte Breite und weicht um wenige Prozent ab.
2. **Lesereihenfolge = Inhaltsstrom.** Das stimmt für LaTeX, Office und die meisten Generatoren, aber nicht für Dateien, die Text in beliebiger Reihenfolge schreiben. Tabellen ergeben Zeilen über Spalten hinweg. Tagged PDF wird noch nicht ausgewertet.
3. **Bidi und Normalisierung fehlen.** Arabisch (pdfjs-ArabicCIDTrueType) kommt in visueller Reihenfolge und als Präsentationsformen (U+FExx). Eine Suche nach arabischen Wörtern schlägt deshalb fehl.
4. **Die Faltung ist einfach.** `ß` passt nicht auf `ss`, und Akzente werden nicht ignoriert („Cafe“ findet „Café“ nicht).
5. **Type3-Schriften ohne ToUnicode** ergeben U+FFFD (pdfjs-perf_text_type3_*). Nicht eingebettete Schriften, die hayro nicht ersetzen kann, liefern bei Nicht-ASCII-Bytes gar keine Glyphen und damit keinen Text.
6. **Unechter Fettdruck** (gleicher Text leicht versetzt zweimal gezeichnet) wird nicht zusammengefasst, nur exakt gleiche Läufe.
7. **Nicht abgedeckt:** Text in Annotationen und Formularfeldern, Named Actions (`NextPage` …) als Ziel, `GoToR`, `QuadPoints` von Links. Diese Fälle kommen als `Target::Action` heraus oder werden übersprungen.
8. **Wiederhergestellte Seitenlisten:** Bei derived-p17-truncated sucht hayro die Seiten per Brute Force und findet 3.120 statt 142. Text und Ziele folgen dieser Liste. Das gehört zur Darstellungstreue in Schritt 1.
9. **Panics werden nur mit `panic = "unwind"` aufgefangen.** Würde das Release-Profil auf `abort` gestellt, müsste die Extraktion wie der Renderer in einen eigenen Thread oder Prozess.

## Alternativen

- **Lücken in hayro schließen:** Font-Metriken (Ascent, Descent, FontBBox) über `OutlineGlyph`/`Type3Glyph` herausgeben, und die Unicode-Zuordnung pro Schrift und Code cachen. Beides sind kleine, gut begründbare Beiträge.
- **Selbst ergänzen:** Mit `unicode-bidi` und `unicode-normalization` (NFKC) ließen sich Lücken 3 und 4 schließen. Für Tagged PDF liefert hayro schon `begin_marked_content` mit den Properties (MCID); die Strukturbaum-Reihenfolge lässt sich über hayro-syntax lesen. Für ungetaggte Mehrspalter wäre eine geometrische Sortierung (XY-Cut) der nächste Schritt.
- **PDFium-Text-API** (`FPDFText_*`) ist ausgereift: Zeichenboxen mit echten Metriken, Suche, Links, Lesereihenfolge-Heuristiken. Sie bringt aber die DLL und die globale Sperre mit, gegen die der Renderer-Spike spricht. Als Vergleich für Tests ist sie brauchbar.
- **lopdf** kann Gliederung und Namensbäume ebenso lesen. Wenn `blatt-pdf` auf lopdf umsteigt, kann der Navigationsteil dorthin wandern, die Textextraktion nicht. Text-Crates auf lopdf-Basis (pdf-extract) liefern kaum Positionen. MuPDF scheidet wegen AGPL aus.

## Folgerungen

1. **Im Viewer im Hintergrund extrahieren:** Die sichtbare Seite zuerst, für die Volltextsuche dann alle Seiten über mehrere Threads mit `for_each_page_text`. Treffer werden seitenweise gemeldet, ein Abbruch erfolgt über `ControlFlow::Break`. Die erste Seite ist nach höchstens 8 ms fertig (plus bis zu 15 ms Öffnen bei sehr großen Dateien), die ganze Suche dauert bei großen Dokumenten unter einer Sekunde.
2. **`PageText` nur für sichtbare Seiten cachen** (LRU, wenige MB). Für wiederholte Suchen in großen Dokumenten einen kompakten Suchtext pro Seite halten statt der Zeichenboxen.
3. **Auswahl und Kopieren** bauen auf `char_at`, Zeichenbereichen und `rects` auf; `text()` liefert die Zwischenablage. Die Gliederungsleiste nutzt `outline()` und `Destination`. Für die Seitenanzeige gibt es `page_labels()`.
4. **Als Nächstes lohnen** Font-Metriken in hayro (Boxen), Bidi und NFKC (Suche in RTL und Kompatibilitätszeichen) und Tagged-PDF-Reihenfolge, in dieser Reihenfolge.

## Nachmessen

```powershell
cargo run --release -p render-spike -- gen target/spike/synthetic
```

```powershell
cargo run --release -p blatt-text --example text-bench -- --query budget target/spike/synthetic/text-1.pdf target/spike/synthetic/text-100.pdf target/spike/synthetic/text-5000.pdf
```

```powershell
cargo run --release -p blatt-text --example text-dump -- corpus/pdfjs-tracemonkey.pdf 0
```

`text-bench` gibt eine Tabellenzeile pro Datei aus. `text-dump` zeigt den Text einer Seite, die Gliederung, die Beschriftungen und die Links.
