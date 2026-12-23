# Seitenrand: Seiten auf ganze Pixel strecken

Stand 23.12.2026 · Paket 6 aus den Bewertungen (Renderer, Vorschlag 6)

Dunkle Seiten hatten rechts und unten eine helle Linie. Sie ist weg, bei jeder Zoomstufe, auch bei gedrehten Seiten und bei Seiten mit `/CropBox`.

## Ursache

- **Angebrochene Pixel:** Eine Seite endet selten auf einem ganzen Pixel. Ihre Größe wird aufgerundet, gezeichnet wurde sie aber mit dem genauen Zoom. Die letzte Zeile und Spalte waren deshalb nur teilweise bedeckt, der Rest blieb weiß.
- **Eine Spalte zu viel:** Seitengröße und Skalierung sind `f32`. Aus 596 wurde manchmal 596,00006 und aufgerundet 597. Diese Spalte war ganz weiß. Das traf auch gewöhnliche Fälle: Eine Briefseite bei 100 % Zoom und 125 % Bildschirmskalierung war 1021 × 1321 statt 1020 × 1320 Pixel groß.

## Lösung

`TileGrid` rechnet beides an einer Stelle aus:

- **Größe in Pixeln**, aufgerundet mit einer kleinen Toleranz.
- **`scale_x` und `scale_y`**, die Pixel je Punkt für jede Achse. Damit füllt die Seite ihre Pixel genau. Sie wird je Achse um weniger als ein Pixel länger, auf die ganze Seite gerechnet.

### Toleranz

Sie beträgt das Vierfache von `f32::EPSILON`, also knapp ein halbes Millionstel der Seitenlänge.

- **Warum nicht einfach `f64`?** Das Produkt wird jetzt in `f64` gerechnet und ist dort exakt. Seitengröße und Skalierung kommen aber schon gerundet an. 596 / 595,276 als `f32` ergibt auch in `f64` etwas mehr als 596.
- **Warum so groß?** Bis zu fünf Rundungen können zusammenkommen: Seitengröße, Zoomstufe, der Faktor für die wirkliche Größe, Bildschirmskalierung und das Produkt daraus. Jede verschiebt das Ergebnis um höchstens eine halbe `EPSILON`. Die Toleranz reicht für acht.
- **Warum im Verhältnis zur Länge?** Der Fehler wächst mit der Länge. Ein fester Wert wie 0,01 Pixel reicht nur bis etwa 30.000 Pixel. Bei größtem Zoom und größter Bildschirmskalierung, die der Kern zulässt, ist eine A0-Seite 860.000 Pixel hoch.
- **Wird etwas abgeschnitten?** Nein. Die Seite wird in ihre Pixel eingepasst, sie wird also höchstens um die Toleranz gestaucht. Bei einer A4-Seite bei 100 % sind das 0,0007 Pixel.

Zwei ältere Vorkehrungen gegen dieselbe Ungenauigkeit sind damit entfallen: der Abzug von 0,01 Pixel beim Einpassen (`zoom.rs`) und der Faktor 0,9999 bei den Miniaturen.

## Wer umrechnet

| Stelle | Faktoren je Achse? | Grund |
| --- | --- | --- |
| `blatt-render-hayro` | ja | zeichnet die Seite |
| `blatt-render-pdfium` | ja | rundete zur nächsten ganzen Zahl, nicht aufwärts. Oft fehlte also die letzte Zeile oder Spalte ganz und blieb durchsichtig |
| `Layout::to_page`, `from_page` | ja, aus `PageSlot` | Zoomen um den Mauszeiger, Sprung zu einem Treffer |
| `scroll.rs`: Sprungziele, aktuelle Stelle | ja, aus `PageSlot` | rechnet Punkt in Pixel um |
| `cover.rs` (`fill`) | ja, Seitengröße jetzt geteilt durch Seitengröße der alten Stufe | jede Stufe füllt die Seite genau; die Ausnahme für den letzten Pixel ist entfallen |
| `tiles.rs` (`whole`) | rechnete schon je Achse | begrenzt jetzt an allen vier Seiten, siehe unten |
| Hervorhebungen (`Hit`, `strips.rs`) | brauchen keine mehr | liegen jetzt in Anteilen der Seitengröße |
| `check.rs` | nein | nimmt fertige Kachelflächen und `on_pixels` |
| `plan.rs`, `bytes_needed`, Miniaturen | nein | rechnen nur mit ganzen Pixeln aus `TileGrid` |
| `tools/render-spike` | nein | setzt Kacheln nur zusammen |

Die Lupe im Fenster ist nur das Zeichen der Suche. Eine Ansicht, die einen Ausschnitt vergrößert, gibt es nicht.

**Hervorhebungen** liegen höchstens einen halben Pixel neben der berechneten Stelle, das ist die Rundung auf ganze Pixel wie bisher. Mit dem alten Faktor wäre am Seitenende bis zu ein ganzer Pixel dazugekommen. Dazu kommt wie bisher höchstens ein halber Pixel, weil hayro die Grundlinie auf ganze Pixel legt.

**Die Verschiebung um 0,0001 Pixel** (`NUDGE`) bleibt. Sie verhindert, dass Buchstaben an Kachelgrenzen zerreißen. Am linken und oberen Rand lässt sie 0,03 von 255 Stufen Weiß durch, das wird zu 0 gerundet. Ohne sie schlägt der Test mit Buchstaben auf der Kachelgrenze weiterhin fehl.

## Weitere Ursachen heller Ränder

**Behoben**

- Unscharfe Ersatzkacheln konnten durch Rundungsfehler links oder oben einen Pixel über die Seite ragen. Nachgerechnet trifft das rund 0,3 % der Fälle. `whole` begrenzt sie jetzt an allen Seiten. Im Fenster beobachtet ist es nicht.

**In Ordnung**

- Gedrehte Seiten, `/CropBox` mit Bruchteilen, mit Versatz, mit negativen Werten oder größer als die Seite, Ursprung weit weg von null, Seiten von wenigen Punkt: überall 0.
- `/UserUnit` wertet hayro nicht aus. Solche Seiten erscheinen zu klein, ihr Rand ist aber dunkel.
- Seite und Schatten im Fenster liegen auf ganzen Pixeln, siehe Bildschirmfotos.

**Offen**

- Seiten unter einem Punkt Breite oder Höhe (0,35 mm) behandelt hayro als einen Punkt groß, zeichnet aber nur den wirklichen Teil. Der Rest bleibt weiß. In echten Dokumenten kommt das nicht vor.

## Messwerte

„Vorher“ ist `efe3631`. Ryzen 5 2600X, RX 580, 125 % Skalierung.

### Rand

Eine schwarze Seite, gezählt sind Größen mit hellem Rand. Hell heißt: ein Pixel über 60 von 255, wie in der Bewertung. Links und oben waren vorher und nachher überall 0.

| Seite | 24 Zoomstufen, rechts / unten: vorher | nachher | 160 eingepasste Breiten, rechts / unten: vorher | nachher | Spalte zu viel: vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- |
| A4 (595,276 × 841,89) | 19 / 16 | 0 / 0 | 11 / 115 | 0 / 0 | 11 | 0 |
| Letter (612 × 792) | 6 / 2 | 0 / 0 | 10 / 113 | 0 / 0 | 10 | 0 |
| A4, 90° und 270° gedreht | 16 / 19 | 0 / 0 | 7 / 123 | 0 / 0 | 7 | 0 |
| A4, 180° gedreht | 19 / 16 | 0 / 0 | 11 / 115 | 0 / 0 | 11 | 0 |
| `/CropBox` mit Versatz und Bruchteilen | 19 / 16 | 0 / 0 | 7 / 112 | 0 / 0 | 7 | 0 |
| dieselbe, 90° gedreht | 16 / 19 | 0 / 0 | 8 / 122 | 0 / 0 | 8 | 0 |
| `/CropBox` mit negativen Werten | 20 / 21 | 0 / 0 | 8 / 132 | 0 / 0 | 8 | 0 |
| 3,3 × 2,7 Punkt | 19 / 23 | 0 / 0 | 7 / 120 | 0 / 0 | 7 | 0 |

Nachher ist nicht nur kein Rand hell, jedes geprüfte Randpixel ist ganz schwarz. Das gilt auch bei Skalierungen von 26,7, 100 und 256 Pixeln je Punkt.

### Text

Vergleich ganzer Seiten vorher und nachher. „Schärfe“ ist die Summe der quadrierten Helligkeitssprünge zwischen Nachbarpixeln. „Verschoben“ sind Blöcke von 48 × 24 Pixeln, die nachher einen Pixel tiefer oder weiter rechts am besten passen.

| Seite | Zoom bei 125 % Skalierung | Größe | Schärfe nachher | verschoben |
| --- | --- | --- | --- | --- |
| Letter: `irs-p17-2023`, Haushaltsanhang, `pdfjs-tracemonkey` | 100 und 125 % | eine leere Zeile und Spalte weniger | 100,00 %, alle Pixel gleich | 0 % |
| dieselben | eingepasst auf 1210 Pixel | gleich | 99,6–100,0 % | 4–6 % |
| dieselben | eingepasst auf 2506 Pixel | gleich, um 0,94 Pixel gestreckt | 100,0–100,4 % | 44–52 % |
| A4: `pdfjs-TAMReview` | 100 und 125 % | gleich, um 0,7 bis 0,8 Pixel gestreckt | 99,4–100,7 % | 71–78 % |

Text wird nicht unscharf. hayro setzt Grundlinien immer auf ganze Pixel, deshalb rutschen Zeilen um einen ganzen oder um keinen Pixel. Nach unten hin sind es mehr. Der Abstand zweier Zeilen ändert sich dadurch an einer Stelle der Seite um einen Pixel.

### Tempo

Ohne Fenster, Millisekunden je Kachel mit 1024 Pixeln Kantenlänge, Mittel über fünf Zoomstufen, Median (kleinster und größter Wert):

| Datei | vorher | nachher |
| --- | --- | --- |
| `irs-p17-2023`, 5 Läufe | 8,46 (8,43–8,49) | 8,43 (8,36–8,48) |
| `pdfjs-TAMReview`, 5 Läufe | 5,47 (5,45–5,50) | 5,42 (5,41–5,55) |
| Zeitung (`commons-napanee-express-1890`), 7 Läufe | 45,8 (44,5–48,2) | 46,7 (45,6–48,4) |

Bei der Zeitung kommt der Unterschied vom Build, nicht vom Strecken: Dieselbe Programmdatei mit abschaltbarer Streckung braucht ohne sie 46,9 ms (43,9–47,5).

`--bench-zoom` mit `irs-p17-2023` im maximierten Fenster, Release-Build mit LTO, je 3 Läufe abwechselnd:

| | vorher | nachher |
| --- | --- | --- |
| Scharf, Schritt 1–12 | 27 ms (24–28) | 28 ms (27–29) |
| Scharf, Schritt 37–48 | 24 ms (22–27) | 23 ms (23–23) |
| Bilder/s | 118,5 (117,9–119,1) | 118,0 (117,8–118,1) |
| Verpasste Bilder | 5 (3–8) | 5 (5–8) |
| Mittlere / längste Arbeit | 0,9 / 5,0 ms | 0,9 / 5,0 ms (längster Lauf 9,7) |
| Privater Speicher am Ende | 524 MB | 526 MB |

`--bench-zoom` mit der Zeitung, ebenso gemessen:

| | vorher | nachher |
| --- | --- | --- |
| Scharf, Schritt 1–12 | 99 ms (96–126) | 97 ms (96–102) |
| Scharf, Schritt 37–48 | 97 ms (97–127) | 96 ms (95–97) |
| Bilder/s | 119,4 (118,9–119,5) | 119,6 (119,5–119,8) |
| Verpasste Bilder | 1 (1–9) | 1 (1–1) |
| Mittlere / längste Arbeit | 0,9 / 4,5 ms | 0,8 / 4,0 ms |
| Privater Speicher am Ende | 663 MB (641–665) | 641 MB (637–645) |

`--bench`, je 3 Läufe abwechselnd. Verpasste Bilder und längste Arbeit für ein Bild:

| Phase | `irs-p17-2023`: verpasst vorher | nachher | Arbeit vorher | nachher | Zeitung: verpasst vorher | nachher | Arbeit vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Scrollen, 1,5 px/pt | 0 (0–0) | 0 (0–1) | 1,3 ms | 1,3 ms | 1 (0–2) | 0 (0–1) | 2,2 ms | 2,2 ms |
| Zoomstufen | 0 (0–0) | 0 (0–0) | 3,4 ms | 3,5 ms | 0 (0–3) | 2 (0–5) | 2,5 ms (2,4–7,3) | 5,3 ms (2,5–7,6) |
| Scrollen, 2,93 px/pt | 0 (0–1) | 0 (0–1) | 4,5 ms | 3,1 ms | 0 (0–1) | 0 (0–0) | 3,1 ms | 2,8 ms |
| Schnelles Scrollen | 0 (0–1) | 1 (1–1) | 3,9 ms | 4,1 ms | 1 (0–1) | 0 (0–0) | 3,5 ms | 3,6 ms |
| Schnelle Zoomfolge | 0 (0–0) | 0 (0–2) | 3,3 ms (3,1–3,6) | 4,5 ms (3,9–6,4) | 0 (0–1) | 0 (0–1) | 3,4 ms | 3,3 ms |

Die Bildrate liegt in allen Phasen und beiden Fassungen bei 119,7 bis 120,0. Etwas höher ist nachher nur die längste Arbeit in der schnellen Zoomfolge bei `irs-p17-2023`. Sie bleibt unter der Zeit für ein Bild (8,3 ms), und in `--bench-zoom` zeigt sich kein solcher Unterschied.

## Geprüft

- `cargo test --workspace --locked`, clippy mit und ohne `bench,pixel-check`, `cargo fmt`
- Pixeltest: 0 von 1.585, 1.475 und 1.637 Bildern falsch. Neu ist das dritte Dokument mit schwarzen Seiten, dort hatte kein Bild einen hellen Rand. Ohne die Streckung findet der Test ihn in 1.466 von 1.649 Bildern.
- Bildschirmfotos von schwarzen Seiten in A4, Letter, gedreht und mit `/CropBox`, am Anfang und nach dem Scrollen, dunkle Oberfläche. OpenGL bei 100 und 125 % und eingepasst, Software-Renderer bei 100 % und eingepasst. Vorher war bei 100 % rechts und unten eine Linie mit Helligkeit 217 bis 255 zu sehen, nachher ist kein helles Pixel mehr da. Zwischen Seite und Schatten bleibt keine Lücke.
- Ohne die Streckung schlägt auch der neue Test in `blatt-render-hayro` fehl, ohne `NUDGE` der mit Buchstaben auf der Kachelgrenze.
- PDFium: alle 6 Tests, darunter einer mit einer schwarzen Seite

## Nicht geprüft

- Bildschirmfotos mit heller Oberfläche und mit anderen Skalierungen als 125 %
- Linux und macOS, andere Grafikkarten
