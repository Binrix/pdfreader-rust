# Einzel- und Doppelseite, Blättern

Stand: 28. Dezember 2026 · nach Schritt 7 aus dem [Fahrplan](fahrplan.md)

Blatt zeigt jetzt auf Wunsch zwei Seiten nebeneinander, mit oder ohne einzelne Titelseite, und blättert auf Wunsch, statt durchgehend zu scrollen. Vorgabe bleibt eine Seite, fortlaufend.

Kurzfassung: Umgeblätterte Seiten sind fast immer schon im ersten Bild scharf, spätestens nach 11 ms, auch bei gehaltener Taste und bei 5.000 Seiten. Zwei Seiten scrollen und zoomen mit 119 bis 120 Bildern pro Sekunde. Start, Scrollen, Zoomen, Suche, Auswahl und Links in der bisherigen Anordnung sind so schnell wie vorher.

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Zwei Seiten nebeneinander, an und aus | Strg+3, Schaltfläche in der Leiste, Menü „Two pages“ |
| Titelseite allein (1, dann 2–3, 4–5 …) | Menü „Cover page on its own“, wählbar bei zwei Seiten |
| Blättern statt durchgehend scrollen | Strg+4, Menü „Page by page“ |

Die Schalter lassen sich beliebig verbinden, das ergibt sechs Anordnungen. Sie gelten für alle Dateien und stehen in `settings.txt` als `two-pages`, `cover-page` und `page-by-page`, jeweils `true` oder `false`.

- **Seitenbreite und Ganze Seite** gelten für das Paar. Eine einzelne Seite in dieser Anordnung ist so groß, als hätte sie eine gleich große Nachbarin; so ändert sich der Zoom an der Titelseite nicht.
- **Umschalten** behält die Lesestelle: Die oberste Zeile bleibt oben. Beginnt die aktuelle Seite erst weiter unten im Fenster und rückt sie neben die vorige, bleibt stattdessen ihr Anfang auf gleicher Höhe. Wer ohne zu scrollen weiter umschaltet, kommt genau an die alte Stelle zurück. Auswahl, Suche und Treffer bleiben; war der aktuelle Treffer zu sehen, ist er es danach auch.
- **Ein Dokument mit einer Seite** bleibt eine mittige Seite.

### Bewegen

| Eingabe | fortlaufend, zwei Seiten | beim Blättern |
| --- | --- | --- |
| Bild auf/ab, Leertaste | wie bei einer Seite; bei „Ganze Seite“ ein Paar weiter | scrollt auf der Seite, an ihrem Ende zur nächsten |
| Pfeil hoch/runter | scrollt | ebenso |
| Pfeil links/rechts | ein Paar weiter; ist es breiter als das Fenster, scrollt es seitwärts | ebenso |
| Pos1/Ende | Anfang und Ende des Dokuments | Anfang der ersten und Ende der letzten Seite |
| Mausrad, Touchpad | scrollt | scrollt auf der Seite, an ihrem Ende eine Seite weiter |
| Scrollbalken | scrollt | springt von Seite zu Seite |
| Ziehen über den Rand | scrollt | scrollt, am Ende der Seite nach 0,6 s zur nächsten |

Rückwärts kommt man am Ende der vorigen Seite an, mit Pfeil links an ihrem Anfang.

**Schnelles Drehen am Rad** (`page_turns`): Zwischen zwei Seiten liegen mindestens 150 ms, ebenso zwischen dem letzten Scrollen auf einer Seite und dem Umblättern. Was dazwischen ankommt, verfällt. Ein Rad, das 100 Rasten in einer Sekunde liefert, blättert also höchstens sieben Seiten, und jede ist zu sehen. Kleine Bewegungen kommen vom Touchpad: Sie blättern, sobald sie zusammen eine Raste ergeben, und je Geste nur einmal. Eine neue Geste beginnt nach 100 ms Ruhe. Ein Wisch, der eine Sekunde ausläuft, blättert so genau eine Seite.

### Warum diese Schalter

Andere Programme:

| | Namen | Tasten |
| --- | --- | --- |
| [Acrobat](https://helpx.adobe.com/acrobat/current/adjusting-pdf-views.html) | Single Page View, Enable Scrolling, Two Page View, Two Page Scrolling, dazu „Show Cover Page in Two Page View“ | – |
| [SumatraPDF](https://www.sumatrapdfreader.org/docs/Keyboard-shortcuts) | Single Page, Facing, Book View, dazu „Show Pages Continuously“ | Strg+6, 7, 8 und C |
| [Edge](https://learn.microsoft.com/deployedge/microsoft-edge-pdf) | Page view: eine oder zwei Seiten, dazu [„Show cover page separately“](https://techcommunity.microsoft.com/discussions/edgeinsiderdiscussions/facing-page-view-in-pdf-viewer/1328232) | – |
| [Okular](https://docs.kde.org/stable5/en/okular/okular/menuview.html) | Single Page, Facing Pages, Facing Pages (Center First Page), dazu Continuous | – |

Ein Strich heißt: in der Hilfe nicht gefunden. Ausprobiert wurden diese Programme nicht.

- **Drei Schalter statt sechs Einträge.** Alle vier Programme trennen „wie viele Seiten nebeneinander“ von „fortlaufend oder nicht“. Acrobat und Edge führen auch die Titelseite als eigenen Schalter. So ist jede Frage einzeln zu beantworten, und keine Anordnung braucht einen Fachbegriff wie „Facing“ oder „Book View“.
- **Tasten:** Strg+3 und Strg+4 setzen die Reihe fort, die mit 0, 1 und 2 schon den Zoom wählt. Die Titelseite hat keine Taste, weil man sie selten umschaltet.
- **Eine Schaltfläche** für zwei Seiten, wie in Edge. Blättern bleibt im Menü: Wer es will, stellt es einmal ein.

## Regeln

**Ausrichtung.** Die Seiten eines Paars beginnen auf gleicher Höhe, denn dort beginnt man zu lesen, und ein Sprung zum Anfang der rechten Seite zeigt auch den der linken. Jedes Paar steht als Ganzes in der Mitte, wie bisher jede Seite. Die Alternative, den Falz immer an derselben Stelle zu haben, bräuchte bei gemischten Größen mehr Breite und stellte schmale Paare neben breiten aus der Mitte. Bei gleichen Seiten ist beides dasselbe. Eine Seite ohne Partner bleibt auf ihrer Seite: die Titelseite rechts, eine letzte links. Zwischen den Seiten sind 4 logische Pixel frei, damit Bilder über beide Seiten erkennbar bleiben und die Ränder sich nicht überdecken.

**Aktuelle Seite.** Welche Reihe zählt, entscheidet wie bisher die wandernde Prüflinie, beim Blättern die Reihe im Fenster. Im Paar zählt die linke Seite, außer von der rechten ist ein größerer Teil der Breite zu sehen. Die Höhe zählt nicht, sonst spränge die Nummer bei verschieden hohen Seiten beim ersten Pixel. Eine Seite, zu der gesprungen wurde, zählt wie bisher bis zur nächsten Bewegung, auch als rechte. Seitenfeld, Miniaturen, Gliederung und die gemerkte Stelle folgen alle dieser Regel. Folge: Beim Scrollen durch Paare erscheinen nur die Nummern der linken Seiten, am Ende eines geraden Dokuments also die vorletzte.

**Maus.** Ein Punkt gehört zur nächsten Seite seiner Reihe; die Mitte zwischen beiden ist die Grenze. Das gilt für Auswahl, Links, Zeiger und Zoom. Die Auswahl läuft deshalb in Lesereihenfolge: linke Seite, rechte Seite, nächstes Paar.

**Zoom am Mauszeiger.** Der Punkt auf der Seite bleibt stehen, auch rechts. Abstände zwischen den Seiten wachsen nicht mit dem Zoom. Ein Punkt dazwischen behält deshalb seinen Abstand zur Seite. Das gilt jetzt auch in der bisherigen Anordnung; vorher rutschte die Ansicht dort je Zoomschritt um einige Pixel.

**Verschieden große Seiten beim Blättern.** „Ganze Seite“ und „Seitenbreite“ passen jede Reihe für sich ein, der Zoom wechselt dann beim Umblättern. Fortlaufend bleibt er wie bisher, weil verschiedene Reihen gleichzeitig zu sehen sind.

## Aufbau

| Modul | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `blatt-view`, `layout` | `Arrangement` (`pairs`, `cover`, `paged`), Reihen, Seiten finden | nein |
| `blatt-view`, `plan` | lädt beim Blättern die Anfänge der Nachbarreihen vor | nein |
| `app/arrange` | Umschalten, Umblättern, Zoom je Reihe | ja |
| `page_turns` | wann Mausrad und Ziehen umblättern | nein |
| `scroll`, `spot`, `trail`, `zoom` | dieselben Aufgaben wie bisher, für Reihen statt Seiten | nein |

**Reihen werden gerechnet, nicht gespeichert.** Welche Seiten eine Reihe bilden, folgt aus der Nummer. `Layout` sucht mit einer Binärsuche über die Reihen und braucht keine zweite Liste. Innerhalb eines Paars sind die Unterkanten nicht sortiert, deshalb sucht nichts mehr über die Seiten selbst.

**Blättern ist ein Layout, kein Sonderfall.** Jede Reihe bekommt mindestens die Höhe des Fensters für sich und steht darin in der Mitte. Eine Ansicht, die in diesem Bereich bleibt (`Layout::room`), zeigt deshalb nie eine andere Reihe. Alles Übrige funktioniert unverändert: Zeichnen, Hervorheben, Suchen, Scrollbalken und vor allem das Vorausladen, denn die nächste Reihe beginnt genau eine Fensterhöhe weiter. Erwogen und verworfen: das bisherige Layout zu behalten und fremde Reihen auszublenden. Dann müssten Zeichnen, Links, Auswahl, Vorausladen und Scrollbalken den Sonderfall jeweils kennen. Der Preis: Das Layout hängt von der Fensterhöhe ab und entsteht beim Ändern der Größe neu.

**Umschalten in einem Schritt.** `Viewer::arrange` setzt Anordnung und Zoom und fragt dann nach der Stelle im neuen Layout. So entstehen ein Layout und ein Plan. Der Start benutzt denselben Aufruf und zeigt deshalb gleich das richtige Bild. Kacheln hängen nicht von der Anordnung ab und bleiben im Cache.

**Erstes Öffnen.** Sind andere Seiten breiter als die erste, stand diese bisher beim Öffnen nicht in der Mitte, und bei „Ganze Seite“ konnte rechts etwas fehlen. Mit Paaren wäre das häufiger geworden. Jetzt beginnt jedes Dokument in jeder Anordnung mit einer ganz sichtbaren ersten Reihe.

**Stelle im Dokument.** Das Format von `recent.txt` ist gleich geblieben. Die Ecke steht jetzt auf der Seite der obersten Reihe, die der aktuellen am nächsten ist, und kann ein negatives `x` haben. So folgt in jeder Anordnung dieselbe Seite darauf. Zurück und Vor merken sich dieselbe Art von Stelle (`Spot`) und damit auch die aktuelle Seite.

## Messwerte

Ryzen 5 2600X, RX 580, 2560×1440 bei 120 Hz, 125 % Skalierung, maximiertes Fenster, Release-Build mit LTO, sonst lief nichts. „Vorher“ ist `20d4a70`, im Programmcode gleich mit `main`, beide Programme abwechselnd. Median, in Klammern kleinster und größter Wert. „Verpasst“ sind Bilder über 12,5 ms, „Arbeit“ ist die mittlere Rechenzeit des UI-Threads je Bild.

### Zwei Seiten und Blättern

`--bench-pages`, ein Lauf je Datei, bei `irs-p17-2023` drei:

| | `irs-p17-2023` | Haushaltsanhang, 1.298 Seiten | Text, 5.000 Seiten |
| --- | --- | --- | --- |
| Paare scrollen, auch schnell | 120 Bilder/s, 0–1 verpasst | 120, 0 | 120, 0 |
| Paare, Zoomstufen | 119, 3 (2–3) verpasst | 120, 3 | 119, 3 |
| scharf nach einer Zoomstufe | 47 ms (46–48) | 61 ms | 35 ms |
| Umschalten: scharf nach | 5 ms, höchstens 51 | 4 ms, höchstens 55 | 7 ms, höchstens 41 |
| Seite umblättern: scharf nach | 3,8 ms, höchstens 6,4 | 3,3 ms, höchstens 10,7 | 3,9 ms, höchstens 4,4 |
| Paar umblättern: scharf nach | 8,3 ms, höchstens 10,3 | 8,5 ms, höchstens 10,0 | 8,8 ms, höchstens 9,2 |
| Taste gehalten, Seiten | 2,5 ms, höchstens 10,2 | 4,7 ms, höchstens 8,6 | 7,0 ms, höchstens 8,3 |
| Taste gehalten, Paare | 4,3 ms, höchstens 10,4 | 5,1 ms, höchstens 10,1 | 8,9 ms, höchstens 9,8 |
| dabei Bilder/s, Paare | 117 (116–117) | 117 | 120 |
| Bild ab bei 113 %, gehalten | 2,2 ms, höchstens 5,1 | 3,8 ms, höchstens 6,7 | 5,9 ms, höchstens 8,1 |
| Privater Speicher am Ende | 515 MB (515–518) | 540 MB | 492 MB |

- **Zeit bis scharf** beginnt mit dem Tastendruck und endet mit dem ersten gezeichneten Bild, in dem alles scharf ist. Bis zur Anzeige kommt höchstens ein Bildtakt (8,3 ms) dazu.
- **Gehaltene Taste:** 30 Seiten je Sekunde, schneller wiederholt Windows nicht.
- **Die neue Seite ist schon da:** Von den 1.425 Umblätterungen dieser fünf Läufe war jede nach höchstens 11 ms scharf, bis auf einzelne schon im ersten Bild. Ein Paar dauert länger, weil bis zu 40 Texturen in diesem einen Bild hochgeladen werden. Bei gehaltener Taste kommen deshalb 117 statt 120 Bilder/s heraus, ohne ein verpasstes Bild über 13,4 ms.
- **Umschalten** ist meist sofort scharf, weil die Kacheln bleiben. Ändert sich mit der Anordnung der eingepasste Zoom, dauert es so lange wie eine Zoomstufe.
- **Speicher:** Das Budget von 256 MB für Kacheln gilt unverändert. Der bisherige Ablauf `--bench` endet mit einer Seite bei 453 MB.
- **Zeitung von 1890**, große gescannte Bilder, ein Lauf: Umblättern im ersten Bild scharf; bei gehaltenem „Bild ab“ und 113 % war die Ansicht in 4 von 75 Schritten noch nicht scharf, als der nächste kam, sonst nach höchstens 28 ms. Das Dokument ist kurz, die gehaltene Taste steht deshalb die meiste Zeit am Ende.
- **Ein Aussetzer:** In einem von sechs Läufen mit `irs-p17-2023` stand das Fenster einmal 338 ms still, während der UI-Thread nichts rechnete (höchstens 5,5 ms Arbeit je Bild). Er kam nicht wieder, die Ursache ist offen.

### Bisherige Anordnung

**Start** mit `--startup`:

| | scharf im ersten Bild, vorher | nachher | Läufe |
| --- | --- | --- | --- |
| `irs-p17-2023`, eine Seite | 244 ms (229–270) | 241 ms (230–261) | je 21 |
| Haushaltsanhang, eine Seite | 242 ms (238–267) | 244 ms (229–310) | je 21 |
| `irs-p17-2023`, zwei Seiten, 100 % | – | 258 ms (242–299) | 9 |
| zwei Seiten, Seitenbreite | – | 267 ms (257–282) | 9 |
| blättern, eine ganze Seite | – | 244 ms (240–262) | 9 |
| blättern, Paare mit Titelseite, ganze Seite | – | 246 ms (242–261) | 9 |

In jeder gemerkten Anordnung ist schon das erste Bild scharf und an der richtigen Stelle. Mit zwei Seiten kommen 15 bis 25 ms dazu, vermutlich weil zwei volle Seiten zu zeichnen sind. Der Speicher nach dem Start ist mit einer Seite gleich (166 MB), mit zwei Seiten 202 bis 209 MB.

**Alles Übrige**, `irs-p17-2023`:

| | vorher | nachher | Läufe |
| --- | --- | --- | --- |
| `--bench`, alle Phasen | 120 Bilder/s, 0–1 verpasst | 120 Bilder/s, 0–1 verpasst | je 5 |
| Arbeit, Scrollen bei 1,5 px/pt | 0,45 ms (0,44–0,47) | 0,46 ms (0,45–0,49) | |
| Arbeit, Zoomstufen | 0,49 ms (0,47–0,52) | 0,50 ms (0,49–0,51) | |
| Arbeit, schnelles Scrollen | 0,54 ms (0,50–0,55) | 0,54 ms (0,53–0,55) | |
| Speicher am Ende | 451 MB (451–456) | 453 MB (450–453) | |
| `--bench-zoom`: scharf nach | 25 ms (21–28) | 25 ms (22–27) | je 5 |
| `--bench-zoom`: verpasst | 5 (2–7) | 5 (4–7) | |
| `--bench-search`: erster Treffer, alle Seiten | 18 ms, 136 ms | 18 ms, 134 ms | je 3 |
| `--bench-find`: Arbeit beim Scrollen mit Treffern | 0,55 ms | 0,50 ms | je 2 |
| `--bench-select`: Arbeit beim Ziehen bei 113 % | 0,74 ms (0,73–0,74) | 0,78 ms (0,76–0,80) | je 2 |
| `--bench-links`: Arbeit, Maus über Links | 0,48 ms (0,44–0,49) | 0,47 ms (0,43–0,47) | je 3 |
| `--bench-matches`: Arbeit, Liste scrollen | 0,67 ms (0,65–0,75) | 0,67 ms (0,65–0,75) | je 3 |

- **Beim Haushaltsanhang** gibt es ebenfalls keinen klaren Unterschied: `--bench` 120 Bilder/s, `--bench-zoom` scharf nach 22 statt 23 ms bei 21 statt 20 verpassten Bildern. Suche, Auswahl und Trefferliste liefen dort nur ein- bis zweimal.
- **Streuung:** Zwei Läufe desselben Programms unterscheiden sich als Ganzes um bis zu 0,1 ms Arbeit je Bild. In den ersten drei Läufen von `--bench` lag die neue Fassung überall 0,07 ms höher, in elf weiteren nicht mehr. Einer davon verpasste bei den Zoomstufen 7 Bilder, die übrigen höchstens eines.
- **Stand der Messungen:** Start (bis auf „Seitenbreite“ und „eine ganze Seite“), `--bench` und `--bench-zoom` sind mit dem endgültigen Stand gemessen. Die übrigen Werte stammen von davor; seither hat sich nur geändert, wo ein Dokument ohne gemerkte Stelle beginnt.
- **Das Layout** hängt weiter von der Seitenzahl ab, entsteht aber wie bisher nur beim Zoomen, dazu jetzt beim Umschalten und beim Blättern bei neuer Fensterhöhe. Je Bild wächst nichts mit der Seitenzahl.

Nachmessen:

```powershell
cargo run --release -p blatt-app --features bench -- --bench-pages datei.pdf
```

## Was PDFs selbst sagen

Der Katalog einer PDF kann eine Anordnung nennen (`/PageLayout`) und die Leserichtung (`/ViewerPreferences` mit `/Direction /R2L`). hayro wertet beides nicht aus, hat aber die Namen und gibt den Katalog her. Lesen ließe es sich wie Gliederung und Seitennamen in `blatt-text`, geschätzt 20 bis 30 Zeilen. Für das erste Bild müsste es allerdings schon beim Öffnen gelesen werden, also aus dem Dokument des Renderers.

Von den 100 Dateien des Korpus nennen 8 eine Anordnung: vier gescannte Bücher `TwoPageRight` (Paare, erste Seite rechts, blättern), vier Testdateien `SinglePage`. Von rechts nach links liest sich eine.

**Vorschlag:**

- **Auf die Anordnung nicht hören.** Sie ist der Wunsch des Erstellers, nicht des Lesers, und eine Anordnung gilt nach der Entscheidung des Nutzers für alle Dateien. Mit `SinglePage` würde Blatt bei gewöhnlichen Dateien ungefragt blättern.
- **Eine Ausnahme lohnt sich:** Hat der Nutzer zwei Seiten eingeschaltet und nennt die Datei `TwoPageRight` oder `TwoColumnRight`, steht ihre erste Seite allein. Das ist eine Aussage über das Buch, nicht über den Geschmack, und der Schalter für die Titelseite wäre dann selten nötig.
- **Auf die Leserichtung hören**, sobald zwei Seiten nebeneinander stehen: Sonst steht in einem japanischen oder arabischen Buch jedes Paar verkehrt herum. Das betrifft die Lage im Paar, die Pfeiltasten links/rechts und die Seite der Titelseite, ist also ein eigener kleiner Schritt.

## Pixeltest

Der Ablauf geht am Ende durch acht Verbindungen aus Anordnung und Zoom, mit Treffern und Auswahl, und schaltet dabei mitten im Rollen um. Dort scrollt, blättert und zieht er. Von den drei Durchläufen beginnt einer mit einer Seite, einer mit Paaren und Titelseite und einer, der mit den schwarzen Seiten, mit Paaren. Dafür sind ältere Abschnitte kürzer. Ergebnis: 0 falsche von 11.848 Bildern in 181 Sekunden, und kein heller Rand an den schwarzen Seiten, auch nicht am Falz. Verglichen wird mit dem, was der Kern verlangt; ob seine Anordnung stimmt, prüfen die Einheitstests.

## Geprüft

- **Tests:** Reihen mit und ohne Titelseite, 1 bis 8 Seiten, verschieden hohe und breite Seiten; Zoom am Zeiger links, rechts und im Falz; ganze erste Reihe beim Öffnen, wenn andere breiter sind; jede Reihe beim Blättern allein im Fenster; Stelle im Dokument in allen Anordnungen und zwischen je zweien; eingepasste Paare ohne Scrollbalken bei 2.700 Fensterbreiten; Rad, Touchpad und Ziehen beim Blättern; Start an der gemerkten Stelle in drei Anordnungen
- **Im Fenster, über Fensternachrichten:** alle Tasten und das Rad in den Anordnungen; Menü und Schaltfläche; Umschalten beim Suchen, Rollen und Ziehen; Auswahl über beide Seiten, ab dem Falz und über den Rand; Links auf der rechten Seite, Zurück und Vor, auch nach dem Umschalten; Zoom mit Strg+Rad rechts, links und am Rand; Fenster mit 620 × 400 und 1900 × 700 Pixeln, offene Seitenleiste; gemischte und gedrehte Seiten, ungerade Zahl, ein und zwei Seiten, 5.000 Seiten, dunkle Seiten; helles und dunkles Aussehen
- **Schließen und wieder öffnen** in allen sechs Anordnungen bei je vier Zoomarten: jedes Mal Pixel für Pixel dasselbe Bild

## Bekannte Lücken

- Kein echtes Touchpad: Die Regel für Gesten ist mit Fensternachrichten und Tests geprüft, die Ruhezeit von 100 ms also geschätzt.
- Beim Blättern gibt es keinen Übergang; die neue Seite steht sofort da.
- Bei eingepasstem Zoom und verschieden großen Seiten ist die nächste Reihe in ihrem eigenen Zoom nicht vorausgeladen. Bis sie scharf ist, steht die Seite in der Schärfe der vorigen da.
- Das Seitenfeld nennt eine Seite, nicht „4–5“.
- Leserichtung von rechts nach links und die Anordnung aus der Datei, siehe oben.
