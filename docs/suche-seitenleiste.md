# Suche, Gliederung und Miniaturen

Stand: 23. Dezember 2026 · Schritt 7 aus dem [Fahrplan](fahrplan.md), ergänzt um den behaltenen Suchtext und die gemalten Hervorhebungen

`crates/blatt-app` sucht jetzt im Dokument und zeigt in einer Seitenleiste Gliederung und Miniaturen. Dazu gibt es einen wiederholbaren Test, der jedes gezeichnete Bild prüft.

Kurzfassung: Der Start ist gleich schnell geblieben (408 statt 409 ms, auch mit offener Seitenleiste). Scrollen und Zoomen laufen weiter mit rund 120 Hz. In einem Dokument mit 5.000 Seiten steht der erste Treffer nach etwa 10 ms, das ganze Dokument ist nach rund 2 s durchsucht. Jede weitere Suche im selben Dokument ist nach etwa 25 ms fertig, weil der Text der gelesenen Seiten erhalten bleibt. Auch tausende Treffer im Bild bremsen nicht mehr: Bei 25 % Zoom sind es 120 statt 90 bis 98 Bilder pro Sekunde.

## Bedienung

### Suche

| Aktion | Eingabe |
| --- | --- |
| Öffnen | Strg+F, Lupe in der Leiste, Menü |
| Nächster Treffer | Enter im Suchfeld, F3 |
| Vorheriger Treffer | Umschalt+Enter, Umschalt+F3 |
| Alle Treffer auflisten | Strg+Umschalt+F, Schaltfläche in der Suchleiste, siehe [trefferliste.md](trefferliste.md) |
| Schließen | Esc, Lupe, Kreuz; eine offene Trefferliste geht mit |

- Gesucht wird beim Tippen, ab dem oberen Rand der Ansicht und am Ende von vorn weiter. Wer weitertippt, bleibt beim selben Ausgangspunkt, der Treffer springt also nicht mit jedem Buchstaben weiter.
- Die Anzeige nennt Treffer und Anzahl, etwa „3 of 17“, während der Suche mit „…“ dahinter. Solange Seiten vor dem Treffer noch fehlen, wachsen beide Zahlen.
- Ohne Treffer steht dort „No matches“. Hat das Dokument gar keinen Text, etwa ein Scan, steht dort „This document has no searchable text“. Ist auf mindestens einer Seite der größte Teil des Texts nicht lesbar, steht dort „No matches, but some text cannot be read“.
- Alle Treffer sind gelb, der aktuelle ist orange und umrandet. Der Text bleibt darunter lesbar.
- Ein Sprung bringt den Treffer in das obere Drittel. Ist er schon mit Abstand zum Rand zu sehen, bewegt sich nichts.
- F3 nach Esc setzt beim letzten Treffer fort. Nach einem Dokumentwechsel mit offener Suchleiste wird im neuen Dokument gesucht.

### Seitenleiste

F4, die Schaltfläche links oder das Menü öffnen und schließen sie. Zustand, Reiter und Breite stehen in `settings.txt` (`sidebar`, `sidebar-tab`, `sidebar-width`); die Trefferliste wird nicht gemerkt, weil ihr beim Start die Suche fehlt. Die Breite lässt sich am Rand ziehen oder dort mit Pfeil links/rechts ändern.

| Liste | Eingabe |
| --- | --- |
| Gliederung | Klick springt, Klick auf den Pfeil klappt auf und zu; Pfeil hoch/runter, Pos1/Ende wählen, Pfeil rechts/links klappt, Enter oder Leertaste springt |
| Miniaturen | Klick springt; Pfeiltasten und Pos1/Ende wechseln die Seite |
| Treffer | Klick springt; Pfeil hoch/runter, Bild auf/ab, Pos1/Ende wählen, Enter oder Leertaste springt |

Die Tasten gelten, wenn die Liste mit Tab angewählt ist. Ein Klick lässt den Fokus im Dokument.

- Der Abschnitt an der Leseposition und die aktuelle Seite sind hervorgehoben, und die Liste folgt ihnen. Ist der Abschnitt in einem zugeklappten Zweig, steht der Zweig für ihn.
- Ein Eintrag ohne Ziel im Dokument klappt nur auf und zu und ist grau, wenn er auch keine Unterpunkte hat.
- Ohne Gliederung steht dort ein Hinweis auf die Miniaturen.
- Bei breiter Leiste stehen mehrere Miniaturen nebeneinander.

### Seitennamen

Nennt das Dokument seine Seiten anders als 1, 2, 3, etwa „iv“ oder „A-3“, zeigen Seitenfeld und Miniaturen diese Namen, daneben steht dann „9 / 120“. Das Seitenfeld nimmt Namen und Zahlen an; passt beides, gilt der Name.

## Aufbau

| Modul | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `search` | Treffer sammeln, aktueller Treffer, Weiterschalten, Anzeigetext | nein |
| `text` | Thread für Text, Gliederung und Seitennamen; Such-Threads | nein |
| `texts` | Suchtext der gelesenen Seiten, bis zu einer Obergrenze | nein |
| `outline` | Gliederung als Zeilen, Aufklappen, Abschnitt zu einer Stelle | nein |
| `labels` | Seitennamen anzeigen und finden | nein |
| `thumbs` | Plätze, Aufträge und Speicher der Miniaturen | nein |
| `list` | Scrollen der langen Listen | nein |
| `rows` | hält eine Liste von Elementen mit wenigen Änderungen aktuell | nein |
| `highlights`, `sidebar` | übertragen das in die Modelle des Fensters | ja |
| `strips` | malt die Hervorhebungen dicht belegter Seiten in Bilder | ja |
| `check` | Pixeltest, nur mit Feature `pixel-check` | ja |

- **Zweites Parsen:** Die Render-Dokumente geben ihren Text nicht heraus. `text` öffnet deshalb ein `TextDocument` auf denselben Daten, aber erst auf die erste Anfrage hin. Gliederung und Seitennamen werden 50 ms nach dem ersten vollständigen Bild angefragt.
- **Suche:** Die Hälfte der Hardware-Threads, höchstens 8, zieht Seiten aus einem gemeinsamen Zähler, beginnend bei der aktuellen. Jede Seite wird einzeln gemeldet. Eine neue Suche erhöht eine Nummer, an der die alten Threads vor der nächsten Seite aufhören. Dafür nimmt `TextDocument::for_each_page_text` jetzt eine beliebige Folge von Seiten statt eines Bereichs.
- **Behaltener Suchtext:** Aus jeder gelesenen Seite entsteht ein `SearchText`. Die nächste Suche nimmt fertige Seiten von dort und liest nur die fehlenden, auch wenn die vorige abgebrochen wurde. Näheres [unten](#suchtext).
- **Hervorhebungen** sind meist Elemente und liegen in Anteilen der Seitengröße. Beim Scrollen und Zoomen ändern sich nur Lage und Größe der Seiten, nicht die einzelnen Treffer. Seiten mit sehr vielen Treffern bekommen stattdessen gemalte Bilder, siehe [unten](#viele-treffer).
- **Miniaturen** sind Zusatzaufträge der `JobQueue` (`replace_spare`). Sie beginnen nur, wenn kein Auftrag der Hauptansicht wartet, und immer nur einer zugleich: Ein laufender Auftrag lässt sich nicht abbrechen, die übrigen Render-Threads bleiben so frei. Gerendert werden die sichtbaren und einige daneben. Die Grenze beträgt 32 MB, das sind bei 125 % Skalierung etwa 250 Seiten. Nachbarn werden nur vorbereitet, soweit sie hineinpassen; sonst würden Miniaturen endlos verworfen und neu gerendert.
- **Lange Listen:** Im Fenster gibt es nur die sichtbaren Zeilen, auch bei 5.000 Seiten.
- Der UI-Thread liest, parst und rendert weiterhin nichts.

Neue Abhängigkeiten im Programm: keine von außen, nur die eigene Crate `blatt-text`. Der Pixeltest braucht `glow` und `png`, beide optional und schon vorher im Abhängigkeitsbaum. Keine davon lädt beim Bauen fertige Binärdateien.

## Suchtext

`SearchText` in `blatt-text` enthält von einer Seite nur, was die Suche braucht:

- **Text** als UTF-8, schon gefaltet (Kleinschreibung, einheitliche Striche und Anführungszeichen). Wörter und Zeilen trennt ein Leerzeichen, ein Trennstrich am Zeilenende steht als U+00AD, ein weicher überall.
- **Lage** je Zeichen als Anfang und Ende in 65.535 Schritten, bezogen auf ein Stück Zeile. Ein Stück umfasst Zeichen mit gleicher Ober- und Unterkante und ist höchstens 512 Punkt lang. Die Genauigkeit hängt deshalb nicht von der Seitengröße ab: höchstens 1/256 Punkt daneben, das ist ein Viertelpixel bei 64 Pixeln je Punkt (3.200 % Zoom auf einem Bildschirm mit 200 %). Bei senkrechtem Text gilt dasselbe in der anderen Richtung.
- Ob die Seite Text hat und ob er größtenteils unlesbar ist, für die beiden Hinweise ohne Treffer.

Die Regeln stehen nur einmal in `search.rs`, und auch `PageText::find` sucht über einen `SearchText`. Beide liefern deshalb zwangsläufig dieselben Treffer und Rechtecke.

**Obergrenze:** 128 MB je Dokument, die Hälfte dessen, was der Viewer für Kacheln verwenden darf. Der Haushaltsanhang mit 1.298 dichten Seiten braucht 69 MB, die Grenze reicht also für etwa 2.400 solcher Seiten. Seiten darüber liest jede Suche neu. Die Grenze gilt für den Suchtext, nicht für die Treffer.

**Freigeben:** Der Suchtext gehört dem Text-Thread und verschwindet mit ihm, wenn das Dokument geschlossen wird. Auch die Treffer der vorigen Suche gibt jetzt ein eigener Thread frei. Bei einem häufigen Buchstaben sind das Millionen, und weil Suchen meist schon fertig sind, wenn der nächste Buchstabe kommt, hätte es den UI-Thread oft getroffen.

## Viele Treffer

Slint zeichnet jedes Element in jedem Bild neu, und FemtoVG berechnet dafür jedes Mal einen Pfad. Bei tausenden Treffern dauert allein das länger als ein Bild. `strips` malt deshalb die gelben Flächen dicht belegter Seiten in durchscheinende Bilder. Die kosten nur einmal Zeit, beim Malen und Hochladen. Der aktuelle Treffer bleibt ein eigenes Element.

**Streifen statt ganzer Seite:** Ein Bild deckt 256 Pixelzeilen der Seite ab und davon nur den Bereich, in dem Treffer liegen. Gemalt wird, was zu sehen ist. Ein Bild je Seite, wie im Versuch der Bewertung, ist bei kleinen Seiten gleich schnell. Bei 200 % Zoom dauerte damit aber das erste Bild 34 ms, mit Streifen 5 bis 8 ms. Ob Streifen 128, 256 oder 512 Zeilen hoch sind, macht keinen Unterschied.

**Wann gemalt wird:** wenn auf jeden Treffer höchstens 4.096 Pixel der Seite kommen und die Seite höchstens 8 Megapixel groß ist. Die Grenze der Bewertung (0,45 Megapixel und 200 Treffer) ist überholt: Seit Kacheln ohne Kopien und ohne Nullen hochgeladen werden, sind Bilder auch auf großen Seiten schneller. Versuch ohne LTO, Suche nach „e“ auf dichten Seiten, Median aus drei Suchen, Rechenzeit des UI-Threads:

| Zoom | Datei | erstes Bild, Elemente | Streifen | danach je Bild, Elemente | Streifen |
| --- | --- | --- | --- | --- | --- |
| 100 % | Haushaltsanhang | 8,9 ms | 3,1 ms | 2,6 ms | 0,4 ms |
| 150 % | Haushaltsanhang | 8,7 ms | 5,9 ms | 2,6 ms | 0,5 ms |
| 200 % | Haushaltsanhang | 5,4 ms | 5,8 ms | 1,6 ms | 0,5 ms |
| 300 % | Haushaltsanhang | 5,6 ms | 8,9 ms | 1,6 ms | 0,6 ms |
| 100 % | `irs-p17-2023` | 7,3 ms | 3,5 ms | 2,8 ms | 0,4 ms |
| 200 % | `irs-p17-2023` | 6,1 ms | 7,8 ms | 2,6 ms | 0,5 ms |

Im laufenden Betrieb sind Streifen immer schneller. Beim ersten Bild hängt es an der Dichte: Um 200 % herum, bei rund 4.000 Pixeln je Treffer, sind beide gleich teuer. Dort liegt die Grenze.

**Neu gemalt** wird ein Streifen nur, wenn er ins Bild kommt oder sich Zoom, Suche oder Farbe ändern. Beim Weiterschalten trifft es nur die Streifen, die der alte oder der neue aktuelle Treffer berührt. Die Ergebnisse einer Seite kommen immer auf einmal, sie kann also nicht halb gemalt sein.

**Auf dem UI-Thread:** Ein Streifen bei 113 % (1.147 × 256 Pixel) dauert rund 0,7 ms, eine ganze Seite bei 25 % rund 0,2 ms. Kommen bei 25 % alle Seiten auf einmal, dauert das ganze Bild 2 ms, beim Tippen höchstens 1,5 ms. Ein eigener Thread lohnt sich deshalb nicht. Ohne ihn können Hervorhebungen auch nie zu einer alten Suche, Stufe oder Seite gehören.

**Speicher:** Es gibt nur Bilder für sichtbare Streifen, zusammen etwa so viele Pixel wie die Ansicht. Eine Briefseite an der Obergrenze braucht im maximierten Fenster höchstens 18 MB und noch einmal dasselbe als Textur. Was aus dem Bild rutscht, wird sofort frei. Die Zeit dafür steckt in den Messwerten unten und fällt nicht auf.

**Aussehen:** Kanten, Farbe und Überlappungen sind wie bei Elementen, die Rechnung ist dieselbe (`on_pixels`). Einziger Unterschied: Ein Bild speichert Farbe und Deckkraft in 256 Stufen, dadurch weichen einzelne Pixel um eine Stufe ab, mit dem Software-Renderer vereinzelt um zwei. Zu sehen ist das nicht.

**Schnellere Puffer:** Die meiste Zeit beim Malen kostete zuerst Slints `SharedPixelBuffer::new`, dessen Schleife der Compiler nicht beschleunigt. `Pixels::with_size` kopiert jetzt stattdessen Nullen hinein. Für eine Kachel mit 256 × 256 Pixeln dauert das 0,07 statt 0,14 ms. Davon haben auch die Render-Threads etwas, im Fenster geht es in der Streuung unter.

## Pixeltest

```powershell
cargo test --release -p blatt-app --features pixel-check --test pixels -- --ignored
```

Der Test öffnet für knapp drei Minuten ein echtes Fenster und braucht deshalb OpenGL. Er scrollt, zoomt, sucht, wählt Text aus, folgt Links und benutzt die Seitenleiste. Jedes Bild wird vor dem Anzeigen aus OpenGL gelesen und mit dem verglichen, was `Viewer::frame()`, Suche und Miniaturen verlangen. Von einem Fehler legt er Bilder im Temp-Ordner ab. Mit einer eigenen Datei:

```powershell
cargo run --release -p blatt-app --features pixel-check -- --check-pixels datei.pdf
```

Das Lesen der Pixel braucht `unsafe`. Es steckt hinter dem Feature `pixel-check`, das ausgelieferte Programm enthält davon nichts.

| Stand | Falsche Bilder |
| --- | --- |
| Vorbereitung testweise zurück in `BeforeRendering` | 198 von 705 |
| Erste Fassung, `text-100` | 0 von 723 |
| Schritt 7, `tests/pixels.rs` | 0 von 1186 |
| Schritt 7, neun Dateien, darunter `text-5000`, `vector-30`, gedrehte Seiten, senkrechte Schrift | 0 von 8505 |
| Gemalte Hervorhebungen, `tests/pixels.rs`, Start bei 100 und 220 % | 0 von 1518 und 0 von 1620 |
| dazu `irs-p17-2023`, Haushaltsanhang, `pdfdiff-VerticalText` | 0 von 4525 |
| Streifen absichtlich um ein Pixel verschoben, `irs-p17-2023` | 275 von 1638 (279 davon mit Streifen) |

Seit den gemalten Hervorhebungen wechselt der Ablauf auch über die Grenze zwischen Elementen und Streifen und schaltet auf beiden Seiten Treffer weiter. Das Testdokument hat dafür überlappende Zeilen und Text über den Seitenrand hinaus. Beide Arten werden mit demselben erwarteten Bild verglichen, und der Test schlägt fehl, wenn eine davon nicht vorkam.

Ein zweites Dokument hat schwarze Seiten. Dort darf kein Bild am Seitenrand hellere Pixel zeigen als direkt daneben (Zeile `EDGES`, siehe [seitenrand.md](seitenrand.md)).

Der Test hat zwei Fehler gefunden, die vor diesem Schritt schon da waren. Beide sind behoben:

- Bei 125 % begann das Dokument auf einem halben Pixel, weil die Leiste darüber 67,5 Pixel hoch war.
- Vergrößerte Ersatzkacheln ragten beim Zoomen für ein, zwei Bilder bis zu drei Pixel über den Seitenrand.

Nicht verglichen werden Bereiche mit Scrollbalken, der Rand des aktuellen Treffers, Schatten und Bedienelemente. Unscharfe Ersatzkacheln dürfen in Grenzen abweichen. Mit dem Software-Renderer läuft der Test nicht.

## Messwerte

Ryzen 5 2600X, RX 580, 2560×1440 bei 120 Hz, 125 % Skalierung, Fenster 1250×1125 Pixel, Release-Build mit LTO, Rechner ohne nennenswerte Last. „Vorher“ ist `f79d2b0`, auf demselben Rechner direkt im Wechsel gemessen.

### Start

Je 11 Läufe, Median, in ms ab `main`.

| | vorher | nachher | nachher, Miniaturen offen |
| --- | --- | --- | --- |
| text-100: erstes Bild, scharf | 409 | 408 | 408 |
| text-100: Fenster sichtbar | 444 | 441 | 447 |
| vector-30: erstes Bild, scharf | 431 | 430 | 431 |
| vector-30: Fenster sichtbar | 471 | 469 | 466 |
| Arbeitsspeicher text-100 / vector-30 | 124 / 133 MB | 125 / 132 MB | 126 / 134 MB |

Die Unterschiede liegen in der Streuung der Läufe. Das Programm ist von 20,9 auf 22,0 MB gewachsen (mit Feature `bench`).

### Bildrate

`--bench`, je ein Lauf. In Klammern der Anteil der Bilder über 12,5 ms.

| Phase | text-100 vorher | nachher | Miniaturen offen | vector-30 vorher | nachher | Miniaturen offen |
| --- | --- | --- | --- | --- | --- | --- |
| Scrollen, 1,5 px/pt | 120,0 (0,0 %) | 120,0 (0,0 %) | 120,0 (0,0 %) | 120,0 (0,0 %) | 120,1 (0,0 %) | 119,8 (0,2 %) |
| Zoomstufen | 119,8 (0,5 %) | 119,9 (0,5 %) | 119,7 (0,8 %) | 119,7 (0,7 %) | 119,6 (0,5 %) | 120,0 (0,3 %) |
| Scrollen, 2,93 px/pt | 120,0 (1,0 %) | 120,0 (1,0 %) | 120,0 (0,8 %) | 120,0 (0,2 %) | 120,1 (0,2 %) | 120,1 (0,0 %) |
| Schnelles Scrollen | 119,2 (0,7 %) | 119,2 (0,7 %) | 119,2 (0,7 %) | 119,2 (0,7 %) | 117,6 (0,7 %) | 119,2 (1,0 %) |
| Schnelle Zoomfolge | 119,4 (1,9 %) | 119,0 (1,9 %) | 119,7 (0,8 %) | 119,4 (1,1 %) | 119,7 (1,1 %) | 119,5 (0,8 %) |
| Speicher am Ende | 407 MB | 404 MB | 423 MB | 423 MB | 424 MB | 428 MB |

Die 117,6 beim schnellen Scrollen mit vector-30 kamen von zwei langen Bildern (38 und 33 ms) in diesem einen Lauf. In je drei weiteren Läufen waren es nachher immer 119,2 und vorher 118,6–119,2 Bilder pro Sekunde.

Mit offenen Miniaturen ist die Dokumentansicht schmaler, die Spalten sind also nicht streng vergleichbar. Nach einem Zoomschritt in eine neue Stufe war die Ansicht nach 32–63 ms scharf, vorher nach 31–56 ms; der höchste Wert fiel beim Zoomen während des Scrollens an. `text-5000` mit offenen Miniaturen: 119,5–120,1 Bilder pro Sekunde, 475 MB am Ende.

### Suche

Vorher ist der Stand `7041e28`, der jede Suche neu lesen ließ. Beide Programme liefen abwechselnd, mit 6 Such-Threads. Angegeben ist der Median, in Klammern kleinster und größter Wert. Die Zeiten im Fenster sind auf ein Bild genau, also etwa 8 ms.

| | Haushaltsanhang (1.298 Seiten) vorher | nachher | `irs-p17-2023` (142 Seiten) vorher | nachher |
| --- | --- | --- | --- | --- |
| Erste Suche, alle Seiten | 966 ms (949–983) | 974 ms (949–991) | 130 ms (124–135) | 125 ms (124–133) |
| Erste Suche, erster Treffer | 10 ms (10–11) | 10 ms (10–11) | 18 ms (11–19) | 18 ms (12–19) |
| Weitere Suche, alle Seiten | 934 ms (925–1.208) | 23 ms (21–25) | 103 ms (101–109) | 19 ms (14–22) |
| „program“ getippt, 150 ms je Buchstabe: fertig nach dem letzten | 941 ms (933–967) | 108 ms (100–125) | 108 ms (100–109) | 9 ms (8–13) |
| Privater Speicher nach der ersten Suche | 359 MB (342–376) | 443 MB (417–463) | 265 MB (264–268) | 270 MB (268–270) |
| davon Suchtext | – | 68,8 MB | – | 4,8 MB |

Erste Suche und Speicher: 15 und 10 Läufe, sonst je 5. Das Suchen allein dauert im Haushaltsanhang rund 12 µs je Seite, der Rest der 23 ms ist Warten auf das nächste Bild und Zeichnen.

- **Erste Suche:** Das Verdichten kostet rund 30 µs je Seite, unter 1 % des Lesens. In einer erzeugten Datei mit 5.000 Textseiten dauerte sie im Fenster 2.724 statt 2.616 ms (5 Läufe), also 4 % länger. Ohne Fenster gemessen gab es dort keinen Unterschied, und zwei Builds mit gleichem Suchcode lagen selbst 33 ms auseinander. Rund 17 ms kostet der zusätzliche Speicher. Der Suchtext belegt dort 108 MB.
- **UI-Thread:** Alle 1.298 Ergebnisse kommen in einem Bild an. Sie entgegenzunehmen dauert höchstens 0,4 ms, bei 5.000 Seiten 1,3 ms. Ein Bündeln ist deshalb nicht nötig. Eine Suche zu beginnen dauert im längsten Fall 0,2 statt 13,7 ms, bei 5.000 Seiten 5 statt 24 ms (Median der Läufe), weil die alten Treffer nicht mehr auf dem UI-Thread freigegeben werden.
- **Bildrate:** Während der ersten Suche 119,2–120,3 Bilder pro Sekunde, wie vorher. `--bench` ohne Suche ist unverändert, auch die Arbeit je Bild (Zeile `WORK`).

`--bench-find` im Haushaltsanhang, je 3 Läufe, Median, noch ohne gemalte Hervorhebungen:

| | vorher | nachher |
| --- | --- | --- |
| „zoom page“ (erste Suche, ohne Treffer) | 941 ms | 958 ms |
| „e“ (weitere Suche) | 971 ms, erster Treffer 12 ms | 38 ms, erster Treffer 12 ms |
| Scrollen mit allen Treffern von „e“ | 119,8 (0,8 %) | 119,6 (0,8 %) |
| Dasselbe bei 33 % Zoom | 103,4 (7,1 %) | 106,0 (5,6 %) |
| Längste Arbeit für ein Bild, während „e“ gesucht wird | 13,7 ms | 15,0 ms |

Die letzten beiden Zeilen betreffen tausende Hervorhebungen gleichzeitig im Bild. Dafür gibt es jetzt die [gemalten Hervorhebungen](#viele-treffer).

### Viele Treffer im Bild

`--bench-find` sucht jetzt bei sechs Zoomstufen nach „e“ und scrollt jeweils zwei Sekunden. Danach schaltet es bei 25 % zehnmal weiter, tippt „ent“ und zoomt mit Treffern durch zehn Stufen. „Vorher“ ist `2be60e1` mit demselben Ablauf. Je 3 Läufe abwechselnd, Release-Build mit LTO, maximiertes Fenster (2560 × 1440), übrige Last höchstens 18 %. Angegeben ist der Median, in Klammern kleinster und größter Wert. „Verpasst“ sind Bilder über 12,5 ms, „Arbeit“ ist die Rechenzeit des UI-Threads je Bild.

**Haushaltsanhang (1.298 Seiten)**

| | Bilder/s vorher | nachher | verpasst vorher | nachher | mittlere Arbeit vorher | nachher | längste Arbeit vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Scrollen, 200 % | 119,9 | 119,8 | 0 (0–2) | 0 (0–0) | 0,7 ms | 0,7 ms | 3,5 ms (3,5–3,9) | 3,9 ms (3,6–4,0) |
| 113 % | 120,1 | 120,1 | 0 (0–0) | 0 (0–0) | 1,9 ms | 0,5 ms | 5,5 ms (5,1–5,6) | 1,8 ms (1,6–2,1) |
| 75 % | 118,4 | 120,0 | 1 (0–2) | 0 (0–0) | 4,2 ms | 0,5 ms | 9,9 ms (9,9–10,1) | 1,2 ms (1,2–1,3) |
| 50 % | 116,5 | 119,9 | 1 (1–1) | 0 (0–1) | 4,5 ms | 0,5 ms | 9,8 ms (9,5–9,8) | 1,2 ms (1,2–1,3) |
| 33 % | 114,9 | 120,0 | 1 (1–2) | 0 (0–0) | 5,0 ms | 0,4 ms | 10,9 ms (10,8–11,2) | 0,9 ms (0,9–1,0) |
| 25 % | 97,6 | 120,0 | 18 (17–22) | 0 (0–0) | 8,2 ms | 0,4 ms | 12,5 ms (12,4–12,8) | 0,6 ms (0,6–0,7) |
| Weiterschalten, 25 % | 117,4 | 120,0 | 1 (1–1) | 0 (0–0) | 6,8 ms | 0,4 ms | 11,8 ms (11,7–12,0) | 1,0 ms (0,9–1,1) |
| Tippen, 25 % | 118,8 | 119,9 | 1 (1–1) | 0 (0–0) | 2,6 ms | 0,5 ms | 10,9 ms (10,8–11,2) | 1,5 ms (1,3–1,5) |
| Zoomen mit Treffern | 112,6 | 119,8 | 24 (22–25) | 0 (0–1) | 3,9 ms | 0,8 ms | 34,7 ms (32,3–36,7) | 5,7 ms (4,6–6,3) |

**`irs-p17-2023` (142 Seiten)**

| | Bilder/s vorher | nachher | verpasst vorher | nachher | mittlere Arbeit vorher | nachher | längste Arbeit vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Scrollen, 200 % | 120,1 | 120,1 | 1 (0–1) | 0 (0–1) | 1,2 ms | 1,3 ms | 3,6 ms (3,4–3,7) | 3,4 ms (3,3–3,5) |
| 113 % | 120,1 | 120,0 | 0 (0–0) | 0 (0–0) | 2,1 ms | 0,5 ms | 5,2 ms (5,1–6,1) | 1,9 ms (1,6–1,9) |
| 75 % | 120,2 | 120,0 | 0 (0–0) | 0 (0–0) | 3,4 ms | 0,4 ms | 6,8 ms (6,7–9,2) | 1,4 ms (1,4–1,5) |
| 50 % | 119,4 | 120,0 | 0 (0–0) | 0 (0–0) | 5,0 ms | 0,4 ms | 8,3 ms (8,1–8,8) | 1,2 ms (1,1–1,2) |
| 33 % | 103,5 | 120,0 | 6 (4–9) | 0 (0–0) | 6,6 ms | 0,4 ms | 11,2 ms (11,0–11,2) | 1,2 ms (1,1–1,2) |
| 25 % | 89,6 | 120,0 | 43 (42–45) | 0 (0–0) | 8,9 ms | 0,4 ms | 14,4 ms (14,3–14,4) | 0,6 ms (0,6–0,6) |
| Weiterschalten, 25 % | 72,0 | 120,0 | 90 (35–90) | 0 (0–0) | 11,6 ms | 0,3 ms | 18,2 ms (17,7–18,6) | 0,9 ms (0,8–0,9) |
| Tippen, 25 % | 105,1 | 119,8 | 10 (9–10) | 0 (0–0) | 3,4 ms | 0,4 ms | 17,4 ms (17,1–17,6) | 1,1 ms (1,0–1,2) |
| Zoomen mit Treffern | 98,3 | 119,6 | 63 (55–64) | 3 (3–4) | 6,7 ms | 0,7 ms | 46,6 ms (45,1–49,2) | 9,7 ms (9,4–10,2) |

**Das erste Bild mit Hervorhebungen**, also die längste Arbeit für ein Bild nach der Suche nach „e“:

| Zoom | Haushaltsanhang vorher | nachher | `irs-p17-2023` vorher | nachher |
| --- | --- | --- | --- | --- |
| 200 % | 2,2 ms (1,9–2,7) | 2,1 ms (1,9–2,1) | 4,7 ms (4,6–7,3) | 5,3 ms (5,0–7,4) |
| 113 % | 0,9 ms (0,9–1,0) | 0,9 ms (0,9–0,9) | 2,3 ms (1,8–2,4) | 2,4 ms (2,3–2,4) |
| 75 % | 8,4 ms (8,2–10,5) | 3,2 ms (3,2–3,5) | 8,3 ms (8,2–8,9) | 2,8 ms (2,6–3,0) |
| 50 % | 18,3 ms (14,2–18,9) | 2,7 ms (2,6–2,7) | 11,6 ms (11,3–11,7) | 2,5 ms (2,3–2,6) |
| 33 % | 11,8 ms (11,7–11,9) | 2,0 ms (1,9–2,1) | 15,7 ms (15,7–15,8) | 1,6 ms (1,6–2,0) |
| 25 % | 13,6 ms (12,8–13,9) | 2,1 ms (1,4–2,3) | 18,3 ms (14,7–18,4) | 1,7 ms (1,7–1,8) |

- **Woher die Zeit kam:** Von einem ersten Bild mit 10,2 ms entfielen 9,8 auf das Zeichnen. Slint wertet dabei die Eigenschaften jedes neuen Elements zum ersten Mal aus, und FemtoVG berechnet die Pfade. Das Anlegen der Elemente davor kostet nur 0,4 ms. Das überflüssig wirkende `visible` je Treffer wegzulassen half nicht.
- **113 und 200 %:** An diesen Stellen stehen wenige Treffer auf den sichtbaren Seiten, deshalb bleibt es dort beim ersten Bild wie vorher. Werte für dichte Seiten stehen [oben](#viele-treffer).
- **Zoomen mit Treffern:** Die drei verbliebenen langen Bilder bei `irs-p17-2023` haben 3 bis 8 ms Arbeit. Dort wird nach einem Schritt die ganze Ansicht neu gemalt.
- **Eine Suche beginnen** dauert höchstens 0,3 statt bis zu 6,8 ms, weil keine tausend Elemente mehr wegfallen.
- **Wenige Treffer:** `arxiv-maidr` mit `--bench-search` hält 120 Bilder/s wie vorher, längste Arbeit 2,7 statt 3,0 ms. Scrollen mit Treffern von „zoom page“ ist unverändert (0,5 ms je Bild).
- **Ohne Suche:** `--bench` und der Start mit `irs-p17-2023` liegen in der Streuung der alten Fassung (erstes Bild 229 statt 231 ms, 7 Läufe).
- **Privater Speicher am Ende:** 696 statt 697 MB beim Haushaltsanhang, 496 statt 518 MB bei `irs-p17-2023`.

Nachmessen:

```powershell
cargo run --release -p blatt-app --features bench -- --bench-type datei.pdf
```

`--bench-type` tippt den ersten Suchtext und sucht danach sechs weitere, `--bench-search` beginnt stattdessen mit einem fertigen Suchtext.

## Geprüft

- Gemalte Hervorhebungen: Bildschirmfotos vorher und nachher mit Suche nach „e“ in `irs-p17-2023`, nach dem Suchen, Weiterschalten und Scrollen. Mit OpenGL bei 25, 50, 100, 150 und 200 % höchstens eine Farbstufe Unterschied, mit dem Software-Renderer bei 25, 50, 100 und 200 % höchstens zwei. Ein Test vergleicht außerdem Streifen bei fünf Zoomstufen Pixel für Pixel mit einzeln übereinandergelegten Flächen.
- Suchtext: 513.775 Suchen über den ganzen Testkorpus (5.551 Seiten, 27,5 Millionen Treffer) im Vergleich mit der Suche davor. Gesucht wurden feste Texte, darunter Striche, Leerzeichen, Sonderzeichen, Chinesisch, Japanisch und Arabisch, und zufällige Stellen jeder Seite, auch über Zeilenenden. Kein abweichender Treffer, die Rechtecke liegen höchstens 0,00397 Punkt daneben
- `cargo test --workspace --locked` ohne Fehler, `cargo clippy --workspace --all-targets --all-features --locked` ohne Warnung; clippy zusätzlich ohne Features, nur mit `bench` und nur mit `pixel-check`
- Alle 100 Dateien des Testkorpus geöffnet, jeweils gesucht, weitergeschaltet, Reiter gewechselt und in die Leiste geklickt: kein Absturz, keine Fehlerausgabe
- Von Hand über Fensternachrichten und Bildschirmfotos: alle Eingaben oben, Dateien ohne Gliederung, ohne Text, mit 5.000 Seiten, mit gedrehten Seiten und mit Seitennamen, Passwortdatei (Meldung wie bisher), Dokumentwechsel bei offener Suche, Ziehen der Breite und Speichern der Einstellungen
- Hell und dunkel, Software-Renderer
- Rollen, Namen, Auswahl und Aufklappzustand in der UI-Automation-Struktur

## Bekannte Lücken

**Nicht geprüft**

- ein echter Screenreader, ein echtes Touchpad
- Wechsel zwischen Bildschirmen mit verschiedener Skalierung bei offener Leiste; Skalierungen außer 125 %
- Linux und macOS, Rechner ohne OpenGL

**Fehlt oder ist schlechter geworden**

- Das Fenster ist jetzt mindestens 620 statt 500 logische Pixel breit, weil die Leiste zwei Schaltflächen mehr hat.
- Öffnet sich die Suchleiste, rutscht das Dokument um ihre Höhe nach unten.
- Auf sehr großen Seiten bleiben Treffer Elemente. Bei 300 % Zoom kosten sie auf dichten Seiten 1,6 ms je Bild und 5,6 ms beim ersten.
- Der Zoom, den manche Gliederungsziele verlangen, wird nicht übernommen. Einträge, die ins Web führen, sind ohne Funktion.
- Miniaturen erscheinen nacheinander, bei aufwendigen Seiten sichtbar. Während Kacheln der Hauptansicht warten, kommt keine dazu.
- Manche PDFs sagen nicht, welche Buchstaben ihre Schrift zeigt. Solcher Text ist sichtbar, wird aber nicht gefunden. Im Testkorpus enthalten 8 von 95 lesbaren Dateien solche Zeichen, in 4 davon ist es der größte Teil des Texts, etwa in `pdfjs-TAMReview`. Dort nennt die Datei nur Glyphennummern der Schrift Cambria; mit der in Windows installierten Cambria ließen sich alle 80 Zeichen zuordnen, die Breiten stimmen überein. Umgesetzt ist das nicht.
- Es gelten die Grenzen von [`blatt-text`](spike-text.md) bei der Suche, etwa bei Arabisch, Hebräisch und Akzenten. Optionen wie „ganzes Wort“ gibt es nicht.
- Der Pixeltest läuft nur auf Anforderung, nicht mit `cargo test`.
