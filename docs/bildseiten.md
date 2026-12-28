# Bildseiten: große Bilder nur einmal entpacken

Stand 23.12.2026 · Paket 7 aus den Bewertungen (Renderer, Vorschlag 5)

Kurzfassung: Gescannte Seiten sind nach einem Zoomschritt früher scharf (JPEG 2000 nach 226 statt 507 ms, eine Zeitung nach 65 statt 101 ms) und brauchen dafür nur noch ein Drittel bis ein Sechstel der Prozessorzeit. Beim Scrollen durch einen Farbscan fehlten vorher in 69 % der Bilder scharfe Kacheln, jetzt in keinem. Text- und Vektorseiten sind unverändert.

## Ursache

hayro entpackt ein Bild immer ganz, auch wenn eine Kachel nur einen Teil davon zeigt, und merkt sich das Ergebnis nicht. Eine Seite mit sechs Kacheln entpackte ihren Scan also sechsmal, dazu auf drei Render-Threads gleichzeitig. Bei `pdfjs-perf_codecs_jpx` sind das 212 von 227 ms je Kachel.

## Was jetzt geschieht

- **Aufzeichnung:** Liegt unter einer Kachel ein großes Bild, zeichnet hayro alle Kacheln dieses Bildes in einen einzigen `RenderContext`. Daraus entsteht jede weitere Kachel in 1 bis 3 ms, um ganze Pixel verschoben (`RasterizerSettings::offset`).
- **Eine für alle Threads:** Die Render-Threads eines Dokuments teilen sich die Aufzeichnungen (`HayroDoc::share`). Wer zuerst kommt, zeichnet. Die anderen warten auf das Ergebnis, statt dasselbe Bild noch einmal zu entpacken.
- **Zwei Seiten zugleich:** Sind zwei Seiten sichtbar, nimmt ein freier Thread zuerst die, an der noch niemand arbeitet (`JobQueue`).

Alles andere geht den alten Weg, Kachel für Kachel.

| Datei | Aufgabe |
| --- | --- |
| `contents.rs` | die Regel: lohnt sich eine Aufzeichnung, und wie groß wird sie? |
| `recordings.rs` | Aufzeichnungen teilen, abwarten, freigeben |
| `area.rs` | Ausschnitte einer Seite in ganzen Kacheln |

## Die Regel

Aufgezeichnet wird, wenn beides zutrifft:

1. Unter der Kachel liegt ein Bild mit **mindestens 1 Megapixel**, und es reicht in weitere Kacheln.
2. Die Aufzeichnung kostet **höchstens ein Viertel mehr** als die Kachel allein.

Aufgezeichnet werden die Kacheln unter diesem Bild, höchstens vier in jede Richtung. So weit bereitet der Viewer auch Kacheln vor.

**Gezählt statt gestoppt.** Die Kosten sind Bildpixel, die zu entpacken sind. Sie stehen im Inhalt der Seite, ohne dass etwas gezeichnet wird. Deshalb fällt die Entscheidung auf jedem Rechner und unter jeder Last gleich aus. Mehr kosten kann eine Aufzeichnung durch:

| Was dazukommt | zählt wie | gemessen |
| --- | --- | --- |
| weitere Bilder, die nicht unter der Kachel liegen | ihre Pixel | |
| Pfade auf der Seite | je 1.000 Bildpixel | 2,2 bis 3 µs je Pfad, das schnellste Format braucht 2,7 ns je Bildpixel |
| weiche Masken (`/SMask` im Grafikzustand) | je Pixel der zusätzlichen Fläche 2 Bildpixel | 3,8 bis 6,5 ns je Pixel; hayro zeichnet sie immer in voller Größe |

**Warum ein Viertel?** Die Aufzeichnung entsteht für die erste Kachel, und die soll nicht merklich warten. Schon die zweite Kachel holt es wieder herein. Kommt keine mehr, ist der Verlust begrenzt.

**Was das Zählen kostet:** Zuerst sieht `Contents::of` nur in die Liste der Bilder einer Seite. Das dauert bei Text einige Mikrosekunden, einmal je Seite. Nur wenn dort ein großes Bild steht, geht es den Inhalt durch (0,01 bis 1,4 ms).

### Am Corpus geprüft

Die Regel wählt 500 von 5.551 Seiten, je nach Zoom:

| Datei | gewählte Seiten bei 1,5 / 2,93 / 7 px/pt | Ein Thread braucht für sein Drittel der Seite bei 2,93 | bei 7 |
| --- | --- | --- | --- |
| `commons-ladies-home-journal-1890` | alle 24 | 492 bis 2.196 → 270 bis 1.101 ms | 2.972 bis 10.031 → 441 bis 1.291 ms |
| `commons-land-planning-cheyenne` | alle 80 | 877 bis 895 → 445 bis 451 ms | 3.911 bis 3.993 → 520 bis 537 ms |
| `commons-napanee-express-1890` | alle 20 | 104 bis 173 → 65 bis 118 ms | 345 bis 544 → 116 bis 216 ms |
| `irs-i1040gi-2023`, Titelblatt | – / 1 / 1 | 457 → 236 ms | 2.179 → 409 ms |
| `commons-cambridge-1890` | 2 / 52 / 52 | 2 Kacheln je Seite, gleich schnell | 720 bis 1.023 → 255 bis 280 ms |
| `commons-ncaa-football-guide` | 0 / 36 / 36 | ebenso | 971 bis 1.398 → 340 bis 368 ms |
| `commons-pocket-handbook-biography` | 0 / 272 / 272 | ebenso | 1.745 bis 1.915 → 459 bis 511 ms |
| `pdfjs-perf_codecs_*`, `-perf_images_scan_*`, `-scan-bad` (6 Dateien) | alle | 59 bis 561 → 34 bis 285 ms | 194 bis 2.102 → 61 bis 299 ms |
| `arxiv-maidr` | 0 / 3 / 4 von 22 | Seite 21 und 22: 67 und 127 → 68 und 127 ms | Seite 9 und 21: 256 und 463 → 257 und 468 ms, Seite 22: 626 → 188 ms |
| `arxiv-medial-parametrization` | 0 / 0 / 1 von 17 | – | Seite 7: 125 → 126 ms |

Gemessen ohne LTO, bis zu drei Seiten je Datei. Bei zwei Kacheln je Seite wird nichts schneller, weil vorher zwei Threads gleichzeitig entpackten. Jetzt ist einer davon frei.

**Auf einem langsameren Rechner** entscheidet die Regel gleich, denn sie misst nichts. Nachgeprüft mit einem Raster-Thread und voller Last durch 12 fremde Prozesse, 3 Läufe: Die Zeitung ist nach 177 statt 207 ms scharf, JPEG 2000 nach 428 statt 812 ms. `vector-30` braucht dann fünfmal so lange wie sonst und wird trotzdem nicht aufgezeichnet (168 und 161 ms). `irs-p17-2023`, 7 Läufe: 90 (83–102) und 94 ms (81–118).

**Erzeugte Grenzfälle** (ein ganzseitiges Bild): Mit 20 Megapixeln und 4.500 Pfaden wird aufgezeichnet, die erste Kachel braucht 61 statt 51 ms, der Anteil eines Threads 66 statt 103 ms. Mit 2 Megapixeln und 10.000 Pfaden oder mit einer weichen Maske auf 20 Megapixeln bleibt es beim alten Weg.

### Verworfene Regeln

Gemessen an 157 Seiten des Corpus bei 2,93 px/pt. „Gewinn“ ist die Zeit eines von drei Threads für seinen Anteil der Seite, vorher minus nachher.

| Regel | Warum nicht |
| --- | --- |
| Grenze in Millisekunden (Versuch der Bewertung: 12 ms) | Hängt am Rechner. Vektorseiten verlieren, wenn sie auf einem langsameren Rechner darüberkommen: `vector-30` 25 → 47 ms. |
| Anteil des Interpretierens an der Kachel | Trennt nicht. Er liegt bei einfachem Text bei 79 %, bei einer Seite mit weichen Masken bei 96 %. Die eine gewinnt nichts, die andere verliert 510 ms. |
| Größe der Bilder auf der Seite | Trennt nicht. 7 Megapixel in einem Bild (Zeitung): 36 bis 49 ms Gewinn. 23 Megapixel in 88 verstreuten Bildern (`arxiv-brdf-hypernetworks`): 77 ms Verlust. |
| Größe der Bilder in den Ressourcen | Ebenso, dazu stehen dort manchmal Bilder, die die Seite nicht zeigt. |
| Eingesparte Pixel über alle Kacheln, geteilt durch drei Threads | Fast richtig, aber die erste Kachel konnte beliebig lange warten. Bei vier getrennten Bildern und starkem Zoom verdrängten sich die Aufzeichnungen gegenseitig: 171 → 329 ms (`arxiv-maidr`, Seite 9). |

**Vorhandene Aufzeichnungen immer nutzen,** auch wenn die Regel für die einzelne Kachel nein sagt: probiert mit `arxiv-maidr`, 5 bis 10 % weniger Prozessorzeit, aber nichts früher scharf (52 und 54 ms, 89 und 89 ms). Nicht übernommen.

### Was die Regel verfehlt

Diese Seiten sind langsam und bleiben es. Ein Gewinn wäre nur bei den ersten drei möglich:

| Seite | je Kachel | Grund |
| --- | --- | --- |
| `pdfjs-perf_text_type3_vector` | 102 ms | Schrift aus gezeichneten Formen, keine Bilder. Aufzeichnen brächte 206 → 105 ms. |
| `pdfjs-perf_structure_forms` | 65 ms | sehr viele Formulare, keine Bilder: 135 → 92 ms |
| `pdfjs-perf_transparency_blend_modes` | 11 ms | ein Bild mit 1 Megapixel, dazu 1.600 Pfade: 32 → 25 ms |
| `pdfjs-perf_transparency_soft_masks`, `-group_stacks` | 127 und 112 ms | weiche Masken, Aufzeichnen kostet 510 und 458 ms mehr |
| `arxiv-brdf-hypernetworks`, Seite 13 | 32 ms | 88 verstreute Bilder, Aufzeichnen kostet 77 ms mehr |

Die ersten drei sind künstliche Prüfdateien von pdf.js. In den geprüften Seiten echter Dokumente kommt so etwas nicht vor.

## Verglichene Wege

Zeitung (`commons-napanee-express-1890`) und JPEG 2000 (`pdfjs-perf_codecs_jpx`), eine Programmdatei mit Schaltern, ohne LTO, Median aus 2 Läufen:

| | ohne Aufzeichnung | eine je Thread (wie im Versuch) | **geteilt** |
| --- | --- | --- | --- |
| Zeitung: scharf nach Zoomschritt | 116 ms | 75 ms | **76 ms** |
| Zeitung: Prozessorzeit | 2.562 ms | 2.078 ms | **875 ms** |
| Zeitung: Speicherspitze | 557 MB | 629 MB | **415 MB** |
| JPEG 2000: scharf | 633 ms | 342 ms | **276 ms** |
| JPEG 2000: Prozessorzeit | 9.422 ms | 5.109 ms | **1.453 ms** |
| JPEG 2000: Speicherspitze | 506 MB | 521 MB | **322 MB** |

**Warum teilen, obwohl die Bewertung davon abriet?** Dort war versucht, Kacheln einer Seite demselben Thread zu geben, ohne Gewinn. Das stimmt, solange alle Threads gleichzeitig anfangen. Neu ist: Drei Threads, die dasselbe entpacken, bremsen sich gegenseitig, und wer später dazukommt, fing bisher von vorn an.

**Zwei Seiten zugleich:** Ohne die Änderung an der `JobQueue` warten oft alle drei Threads auf die erste Seite. Zwei sichtbare Seiten aus `commons-land-planning-cheyenne` waren nach 934 ms scharf (ohne Aufzeichnung), nach 701 ms (geteilt) und nach 420 ms (geteilt, mit Verteilung).

**Reichweite:** 2, 3, 4 und 6 Kacheln in jede Richtung verglichen. Beim Scan mit 1.000 bis 1.600 % Zoom ist alles fertig nach 387, 311, 179 und 176 ms. Mehr als vier bringt nichts und verzögert die erste Kachel.

### Bilder in hayro behalten

**Ohne Änderung an hayro geht es nicht.** `RenderCache` hat keine öffentlichen Felder, und `render_into` baut sein Zeichengerät selbst. Ein eigenes `Device` bekäme die Bilder zwar entpackt (`RasterImage::with_rgba`), müsste dann aber auch Schrift, Pfade und Masken selbst zeichnen.

**Was es zusätzlich brächte:** Eine Aufzeichnung gilt für eine Zoomstufe, nach jedem Zoomschritt wird einmal neu entpackt. Mit den Bildern im Speicher entfiele auch das. Übrig blieben Verkleinern und Zeichnen, aus den Messungen oben gerechnet:

| | erste Kachel nach dem Zoomen heute | geschätzt |
| --- | --- | --- |
| JPEG 2000 (`pdfjs-perf_codecs_jpx`) | 227 ms | 15 ms |
| Scan (`commons-land-planning-cheyenne`) | 364 ms | 25 bis 40 ms |
| Zeitung | 36 bis 50 ms | 19 bis 28 ms |

**Aufwand:** Die Stelle ist `ImageXObject::decoded_image` und `decoded_mask` in `hayro-interpret`. Nötig sind ein Speicher mit Obergrenze in Bytes, ein Schlüssel aus Bild und Auflösung (JPEG 2000 entpackt verkleinert) und eine Möglichkeit, ihn unter den Threads zu teilen und zu leeren. Ich schätze 100 bis 150 Zeilen mit Tests, als Beitrag zu hayro oder als eigene Kopie. Bei einem Scan mit 50 Megapixeln belegt er 50 MB in Graustufen und 150 MB in Farbe. Gebaut ist nichts davon.

## Speicher

- **Freigeben:** Eine Aufzeichnung verschwindet eine Sekunde nach ihrer letzten Kachel, auch wenn der Nutzer nichts mehr tut. Der Arbeiter-Thread wartet so lange auf den nächsten Auftrag und räumt dann auf. Beim Zoomen gehen die der alten Stufe sofort.
- **Anzahl:** höchstens drei je Dokument. Mit einer oder zwei verdrängten sich zwei sichtbare Seiten und der Vorrat gegenseitig.
- **Große Bilder:** höchstens 512 MB je Aufzeichnung, das sind 134 Megapixel. Darüber gilt der alte Weg. Eine kleinere Grenze spart nichts, denn hayro braucht denselben Speicher auch für jede einzelne Kachel, nur kürzer. Beim Scan `commons-ladies-home-journal-1890` mit 300 bis 640 % Zoom: Spitze 982 MB ohne und 972 MB mit Aufzeichnung.
- **Große Zoomstufen:** hayro behält kein Bild größer als sein Original. Dazu kommt höchstens eine Fläche von 9 × 9 Kacheln.

**Arbeiterwechsel nach 30 Kacheln:** Die Aufzeichnungen gehören jetzt dem Dokument und überstehen ihn. Gezählt werden weiter alle Kacheln. Nur gezeichnete zu zählen war schneller (Schärfe nach schnellen Zoomschritten 61 statt 68 ms), kostete bei der Zeitung aber 180 MB mehr, weil hayros eigener Speicher seltener geleert wurde.

## Vorrats-Kacheln

Nach einem Zoomschritt nimmt ein Thread eine sichtbare Kachel erst, wenn seine laufende fertig ist. hayro lässt sich nicht unterbrechen. Vorher rechneten oft alle drei Threads an der nächsten Seite, die gerade niemand mehr brauchte.

Jetzt zeichnet nur einer, die anderen warten auf ihn. Wird ihr Auftrag abgebrochen, sind sie nach 1 bis 2 ms frei. Und wer später fertig wird, beginnt nicht noch einmal von vorn, sondern nimmt das Ergebnis des ersten. An der Zahl der Vorrats-Kacheln ändert sich nichts.

Beispiel aus dem Ablaufprotokoll von `commons-land-planning-cheyenne`, ein Zoomschritt, während die nächste Seite vorbereitet wird: Der wartende Thread bricht nach 1,6 ms ab und beginnt mit der sichtbaren Seite. Der zeichnende wird nach 400 ms fertig und nimmt dann das Ergebnis der anderen.

Wie viel das ausmacht, zeigt „schnell gezoomt“ in den Messwerten: Der nächste Zoomschritt kommt 0,1 s nach dem letzten, also mitten in den Vorrats-Kacheln. Der Scan ist dann genauso schnell scharf wie nach einer Pause (376 und 392 ms), vorher dauerte es länger (664 und 626 ms).

## Messwerte

Ryzen 5 2600X, RX 580, 2560×1440 bei 120 Hz, 125 % Skalierung, Release-Build mit LTO. „Vorher“ ist `29afb9b`. Beide Programme liefen abwechselnd, die übrige Last lag bei 1 bis 21 %. Angegeben ist der Median, in Klammern kleinster und größter Wert.

### Ohne Fenster

Viewer, Warteschlange und drei Render-Threads wie in der App, Ansicht 2560 × 1283, je 5 Läufe. „Scharf“ ist der Mittelwert aus 8 Zoomschritten, die jeweils alles zu Ende rendern lassen. „Schnell gezoomt“: 10 Schritte, der nächste kommt 0,1 s, nachdem alles scharf ist. „Geöffnet“: bis die erste Ansicht scharf ist, ohne das Lesen der Datei.

| | JPEG 2000 vorher | nachher | Zeitung vorher | nachher |
| --- | --- | --- | --- | --- |
| Geöffnet | 468 ms (466–474) | 220 ms (217–223) | 85 ms (84–85) | 54 ms (52–55) |
| Erste sichtbare Kachel | 264 ms (260–267) | 218 ms (217–219) | 59 ms (59–60) | 57 ms (57–57) |
| **Scharf** | 507 ms (502–510) | **226 ms** (224–226) | 101 ms (101–102) | **65 ms** (64–67) |
| Schnell gezoomt: scharf | 520 ms (518–534) | 224 ms (222–224) | 100 ms (98–102) | 64 ms (63–64) |
| Prozessorzeit für 8 Schritte | 7.609 ms | 1.203 ms | 2.172 ms | 797 ms |
| Privater Speicher am Ende | 233 MB | 244 MB | 432 MB | 394 MB |
| Speicherspitze | 505 MB (492–506) | 322 MB (322–322) | 553 MB (543–555) | 405 MB (402–410) |

| | Scan 1 vorher | nachher | Scan 2, zwei Seiten sichtbar, vorher | nachher |
| --- | --- | --- | --- | --- |
| Geöffnet | 530 ms (509–535) | 319 ms (311–464) | 239 ms (226–249) | 183 ms (173–196) |
| Erste sichtbare Kachel | 308 ms (306–320) | **382 ms** (378–387) | 361 ms (354–370) | 311 ms (309–330) |
| **Scharf** | 626 ms (622–651) | **392 ms** (389–399) | 781 ms (766–783) | **346 ms** (341–364) |
| Schnell gezoomt: scharf | 664 ms (657–721) | 376 ms (371–378) | 1.036 ms (1.004–1.050) | 378 ms (377–390) |
| Prozessorzeit für 8 Schritte | 12.781 ms | 2.734 ms | 18.578 ms | 3.906 ms |
| Scrollen, 3.000 px/s: Bilder mit unscharfen Stellen | 21 % | 5 % | 69 % | 0 % |
| Privater Speicher am Ende | 309 MB | 394 MB | 283 MB | 344 MB |
| dasselbe 3,5 s später | 309 MB | 302 MB | 283 MB | 284 MB |
| Speicherspitze | 517 MB (507–518) | 444 MB (444–448) | 919 MB (917–921) | 877 MB (876–877) |

Scan 1 ist `commons-ladies-home-journal-1890`, Scan 2 `commons-land-planning-cheyenne`.

Text und Vektoren, Zoomschritt bis scharf:

| | vorher | nachher |
| --- | --- | --- |
| `irs-p17-2023` | 16 ms (16–16) | 16 ms (16–17) |
| `govinfo-budget-2025-appendix` | 12 ms (12–12) | 12 ms (12–12) |
| text-100 | 13 ms (13–13) | 13 ms (12–13) |
| `vector-30` | 34 ms (34–36) | 34 ms (34–35) |

Auch Öffnen, erste Kachel, Prozessorzeit und Speicher sind bei diesen vier gleich, die Streuung ist größer als jeder Unterschied.

**Starker Zoom** (300 bis 640 %, Scan 1, ohne LTO, ein Lauf, Aufzeichnung ab- und zugeschaltet): erste sichtbare Kachel nach 435 und 512 ms, scharf nach 1.392 und 537 ms, alles fertig nach 4,0 und 0,7 s, Prozessorzeit 35,5 und 7,1 s.

### Im Fenster: viele Zoomschritte

`--bench-zoom`, 48 Schritte, je 3 Läufe:

| | JPEG 2000 vorher | nachher | Zeitung vorher | nachher | Scan 1 vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- |
| Scharf, Schritt 1–12 | 510 ms | 235 ms | 101 ms | 64 ms | 661 ms | 377 ms |
| Scharf, Schritt 37–48 | 518 ms | 236 ms | 94 ms | 61 ms | 619 ms | 378 ms |
| Längster Schritt | 596 ms | 314 ms | 120 ms | 78 ms | 792 ms | 403 ms |
| Privater Speicher am Ende | 429 MB | 456 MB | 620 MB | 566 MB | 504 MB | 498 MB |
| Bilder/s | 119,9 | 119,9 | 120,0 | 119,6 | 120,0 | 120,0 |
| Verpasste Bilder | 3 (0–25) | 5 (0–5) | 1 (1–2) | 3 (1–4) | 5 (4–6) | 1 (1–3) |
| Längste Arbeit | 4,8 ms | 10,1 ms | 4,4 ms | 3,9 ms | 5,5 ms | 4,6 ms |

| | `irs-p17-2023` vorher | nachher | text-100 vorher | nachher | `vector-30` vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- |
| Scharf, Schritt 1–12 | 27 ms | 27 ms | 20 ms | 20 ms | 36 ms | 36 ms |
| Scharf, Schritt 37–48 | 27 ms | 27 ms | 19 ms | 19 ms | 36 ms | 36 ms |
| Privater Speicher am Ende | 528 MB | 513 MB | 455 MB | 456 MB | 487 MB | 482 MB |
| Verpasste Bilder | 2 (2–3) | 2 (1–3) | 4 (2–4) | 2 (1–2) | 1 (1–5) | 1 (1–2) |

### Im Fenster: Zoomen und Scrollen

`--bench`, je 3 Läufe. Zeit, bis ein Zoomschritt in eine neue Stufe scharf ist:

| Schritt auf | Zeitung vorher | nachher | Scan 1 vorher | nachher | Scan 2 vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- |
| Öffnen, erste Ansicht scharf | 286 ms | 258 ms | 793 ms | 369 ms | 619 ms | 462 ms |
| 141 % | 161 ms | 110 ms | 668 ms | 329 ms | 371 ms | 172 ms |
| 176 % | 201 ms | 120 ms | 936 ms | 339 ms | – | 468 ms |
| 220 % | 228 ms | 147 ms | – | 375 ms | – | 482 ms |
| 113 %, beim Scrollen | 251 ms | 105 ms | – | – | 830 ms | 520 ms |
| schnell: 220 % | 185 ms | 94 ms | – | 835 ms | – | 785 ms |

„–“: Der nächste Schritt kam, bevor alles scharf war, also nach 1 s bei einzelnen und nach 0,12 s bei schnellen Schritten.

| Scrollen | Zeitung vorher | nachher | Scan 1 vorher | nachher | Scan 2 vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- |
| Bilder/s, 1,5 px/pt | 120,0 | 120,0 | 120,0 | 120,0 | 120,1 | 120,0 |
| Bilder/s, 2,93 px/pt | 120,0 | 120,0 | 119,8 | 120,0 | 119,9 | 120,0 |
| Verpasste Bilder, 2,93 px/pt | 0 (0–0) | 0 (0–3) | 2 (2–2) | 0 (0–1) | 1 (0–1) | 0 (0–1) |
| Verpasste Bilder, 1,5 px/pt schnell | 0 (0–0) | 0 (0–5) | 0 (0–0) | 0 (0–1) | 0 (0–0) | 2 (1–2) |
| Bilder mit weißer Fläche nach Zoomen im Scrollen | 15 | 0 | 276 | 259 | 70 | 35 |
| Privater Speicher am Ende | 608 MB | 498 MB | 528 MB | 524 MB | 405 MB | 431 MB |

`irs-p17-2023`, 6 Läufe: alle Zoomschritte innerhalb der Streuung gleich, 0 verpasste Bilder, 444 statt 454 MB am Ende.

### Was schlechter wird

- **Erste sichtbare Kachel bei Scan 1:** 382 statt 308 ms. Die Aufzeichnung nimmt dort drei weitere Bilder in JPEG 2000 mit, zusammen 5 Megapixel, die nicht zur ersten Kachel gehören. Dieses Format braucht je Pixel rund zehnmal so lange wie die anderen. Die Regel zählt nur Pixel. Das Format mitzuzählen, würde die Seite ausschließen und damit den größeren Gewinn verschenken.
- **Einzelne Bilder beim schnellen Scrollen in Scan 2:** 2 von rund 300 verpasst statt 0, die längste Arbeit des UI-Threads 6,7 statt 2,3 ms. Ich vermute, dass jetzt viele fertige Kacheln auf einmal eintreffen, die vorher gar nicht rechtzeitig fertig wurden. Untersucht ist das nicht. In den 48 Zoomschritten sind es bei Zeitung und JPEG 2000 im Median 2 verpasste Bilder mehr, dort streuen aber beide Fassungen stärker.
- **Speicher kurz nach dem Zeichnen:** bei den Scans 60 bis 85 MB mehr, solange die Aufzeichnungen leben. Nach einer Sekunde Ruhe sind sie weg.

## Geprüft

- **Pixel:** 3.216 Kacheln aus dem Corpus, vorher gegen nachher, bis zu 4 Seiten je Datei in vier Zoomstufen. 3.187 sind gleich.
  - 16 weichen um 1 von 255 Stufen ab, in höchstens 110 Pixeln.
  - 13 Kacheln eines Scans (`commons-ladies-home-journal-1890`) weichen in höchstens 356 von einer Million Pixeln ab, dort aber um bis zu 214 Stufen. In der nachgesehenen Kachel liegen alle in einer einzigen Spalte. hayro nimmt beim Verkleinern die nächstliegende Bildspalte. Liegt sie genau zwischen zweien, entscheidet die Rundung, und die hängt davon ab, wo der Ausschnitt beginnt. Zu sehen ist davon nichts.
  - Alle Kacheln dieses Vergleichs zu rendern, dauert 17 statt 129 s.
- **Tests:**
  - Kacheln aus einer Aufzeichnung gleichen Pixel für Pixel der Seite am Stück, auch mit Buchstaben auf der Kachelgrenze und bei gestreckten Seiten. Schwarze Seiten sind bis zum Rand schwarz, auch gedreht und mit `/CropBox`.
  - Regel: großes und kleines Bild, nur Vektoren, nur Text, Bild in einem Formular, gedrehte Seite, Bild nur auf einem Teil der Seite, viele Pfade, weiche Maske, viele Bilder, starker Zoom, riesiges Bild.
  - Wechsel von Zoom, Seite und Dokument, zwei Threads an derselben Seite, Abbruch vor und während des Wartens, Freigeben nach einer Sekunde, Wechsel des Arbeiters, Absturz des zeichnenden Threads, Reihenfolge in der Warteschlange.
- **Pixeltest im Fenster:** 0 von 531 und 0 von 536 Bildern falsch, kein heller Rand an schwarzen Seiten
- **Bildschirmfotos** vorher und nachher mit OpenGL: Zeitung, Scan 1 und Scan 2, je vier Zoomstufen, am Anfang und nach dem Scrollen, einmal mit Miniaturen. Alle 24 Paare sind gleich.
- `cargo test`, clippy mit und ohne `bench,pixel-check`, `cargo fmt`

## Nicht geprüft

- Andere Rechner, Linux und macOS. Die Regel hängt nicht am Rechner, wohl aber die gemessenen Verhältnisse, etwa 1.000 Bildpixel je Pfad.
- Echte Präsentationen und Landkarten mit großem Hintergrundbild. Der Corpus enthält keine, dafür gibt es erzeugte Dateien.
- Ein wirklicher Absturz von hayro mitten in einer Aufzeichnung. Nachgestellt ist nur, dass der nächste Thread dann selbst zeichnet.
