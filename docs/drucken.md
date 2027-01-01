# Drucken

Stand: 29. Dezember 2026 · nach Schritt 15 aus dem [Fahrplan](fahrplan.md)

Blatt druckt unter Windows über den Druckdialog des Systems. Jede Seite wird in Druckauflösung gerendert und passend auf das Papier gesetzt.

Kurzfassung: Ein Druck braucht rund 0,35 bis 0,6 s je Seite bei 600 dpi. Der Speicher hängt nicht von der Zahl der Seiten ab. Das Fenster bleibt dabei bedienbar, der Fortschritt steht oben rechts und lässt sich abbrechen. Start, Scrollen und Zoomen sind so schnell wie vorher. Unter Linux und macOS gibt es das Drucken noch nicht, und auch keinen Menüeintrag dafür. Auf Papier sind bisher drei Testseiten gedruckt, einseitig und ohne den Dialog; alles andere ist nur nach PDF geprüft.

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Drucken | Strg+P oder Menü „Print…“; der Dialog beginnt mit allen Seiten |
| Nur die aktuelle Seite | Menü „Print current page…“; der Dialog beginnt mit dieser Seite |
| Seitenbereich | im Dialog „Benutzerdefinierter Bereich“, etwa `2-4, 7, 10-12` |
| Druck abbrechen | „Cancel“ in der Anzeige oben rechts |

- **Aktuelle Seite:** Der Dialog von Windows 11 hat dafür keine Auswahl, auch wenn ein Programm sie anfordert. Deshalb gibt es den zweiten Menüeintrag. Er öffnet denselben Dialog, dort steht die Seite schon als Bereich.
- **Kopien** bietet der Dialog nur an, wenn der Druckertreiber sie meldet. „Microsoft Print to PDF“ meldet keine.
- **Fortschritt:** „Printing page 12 of 142“ mit Balken. Nach der letzten Seite steht dort „Finishing…“, solange Windows das Dokument abschließt; dann geht Abbrechen nicht mehr.
- **Währenddessen** lässt sich lesen, suchen, zoomen und eine andere Datei öffnen. Gedruckt wird weiter das Dokument, mit dem es begonnen hat. Ein zweiter Druck geht erst danach, bis dahin kommt ein Hinweis.
- **Fenster schließen:** Der Druck geht zu Ende, dann beendet sich Blatt von selbst. Wer bis dahin noch etwas ändert, wird vorher gefragt. Das Fenster bleibt so lange offen und sagt es. Wer nicht warten will, bricht den Druck ab.
- **Druckverbot:** Verbietet die PDF das Drucken, öffnet sich kein Dialog, und unten steht „The author of this document does not allow printing“. Das gilt für Strg+P und beide Menüeinträge, aber nicht für den, der die Datei mit dem [Passwort des Eigentümers](passwort.md#benutzer-und-eigentümer) geöffnet hat. Erlaubt sie nur das Drucken in voller Qualität nicht, druckt Blatt wie sonst. Woher Blatt das weiß, steht in [textauswahl.md](textauswahl.md#kopierverbot).
- **Meldungen:** Am Ende steht unten „Sent 12 pages to …“. Fehler des Druckers und Seiten, die sich nicht zeichnen ließen, kommen als Meldung, die stehen bleibt. Wer einen der Dialoge abbricht, bekommt keine.

Gedruckt wird das Dokument, nicht die Ansicht. Suchtreffer, Auswahl und dunkles Aussehen zeichnet Blatt getrennt von der Seite; der Druck fragt nur den Renderer und bekommt sie nie zu sehen.

## Wie eine Seite auf das Papier kommt

- **Größe:** so groß wie möglich im bedruckbaren Bereich, das Seitenverhältnis bleibt. Kleinere Seiten werden also vergrößert, größere verkleinert.
- **Lage:** in der Mitte des Blatts. Sind die Ränder des Druckers ungleich, so nah an der Mitte, wie sie es erlauben.
- **Hoch- und Querformat:** Jede Seite bekommt das Papier, das zu ihr passt, auch innerhalb eines Dokuments. Eine Drehung in der PDF (`/Rotate`) ist dabei schon berücksichtigt. Was im Dialog unter „Ausrichtung“ steht, gilt deshalb nicht.
- **Papier, das sich nicht drehen lässt:** Dann dreht Blatt die Seite, wenn sie so größer wird.
- **Beidseitig:** Alle Seiten behalten die Ausrichtung der ersten, denn ein Blatt kann nur eine haben. Druckt Blatt die Kopien selbst, beginnt jede auf einem neuen Blatt.
- **Auflösung:** die des Druckers, höchstens 600 dpi. Darüber wächst der Aufwand mit jeder Verdoppelung auf das Vierfache, ohne dass man es sieht.

## Entscheidungen beim Bau

**Seiten als Bilder über GDI.** Blatt rendert jede Seite selbst und gibt sie dem Drucker als Bild.

| Weg | Warum (nicht) |
| --- | --- |
| **GDI mit gerasterten Seiten** | Genau das Bild, das auch auf dem Bildschirm steht. Jeder Windows-Drucker kann es, und die Crate `windows` ist schon im Programm |
| Text und Linien als GDI- oder XPS-Befehle | Schärfer jenseits von 600 dpi und kleinere Aufträge. hayro gibt aber nur Pixel her; nötig wäre ein zweiter Renderer mit eigenen Fehlern |
| Die PDF-Datei an Windows geben (`Windows.Data.Pdf`) | Ein anderer Renderer als auf dem Bildschirm: Der Druck könnte anders aussehen als die Ansicht |
| Die Datei mit dem Standardprogramm drucken | Braucht ein zweites PDF-Programm; ohne Fortschritt, Abbruch und verlässliche Fehler |

Der Nachteil: Die Aufträge sind groß, und in einer gedruckten PDF lässt sich kein Text markieren.

**Eigene Crate `blatt-print`.** Die Win32-Aufrufe brauchen `unsafe`. Es steht in einem einzigen Modul, wie bei `blatt-dialog`. Einpassen, Reihenfolge und Zusammensetzen kommen ohne Windows aus und laufen in den Tests auf jedem System.

**Das Dokument wird ein zweites Mal geöffnet,** aus denselben Bytes im Speicher und mit demselben Passwort. So warten Druck und Bildschirm nie aufeinander.

**Zwei Raster-Threads.** Der größere Teil der Zeit gehört dem Drucksystem, und das arbeitet mit einem. Mehr nähme nur dem Fenster Rechenzeit weg.

**Das Verbot prüft die App.** Der Druck-Thread fragt danach, bevor er den Dialog öffnet. `blatt-print` kennt es nicht und druckt, was es bekommt; auch `to-pdf` unten fragt nicht.

**Weiße Flächen werden nicht geschickt.** Lücken ab 128 Pixelzeilen lässt Blatt aus, Seiten ohne Farbe gehen als Graustufen an den Drucker. Das macht die Aufträge kleiner.

## Aufbau

| Modul in `blatt-print` | Aufgabe | `unsafe` |
| --- | --- | --- |
| `order` | welche Seiten in welcher Reihenfolge, Kopien, leere Rückseiten | nein |
| `paper` | Lage auf dem Papier, Drehung, Kacheln und Streifen | nein |
| `picture` | setzt Kacheln zu einem Bild zusammen, Graustufen, weiße Lücken | nein |
| `job` | druckt Seite für Seite über den Trait `Printer`, Abbruch und Fehler | nein |
| `windows` | Dialog (`choose`) und Drucker (`WindowsPrinter`), nur unter Windows | ja |

| Modul in `blatt-app` | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `printing` | ein Auftrag auf eigenem Thread, vom Dialog bis zur letzten Seite | nur das Fenster |
| `app/print` | Fortschritt, Meldungen, Beenden | ja |
| `PrintProgress` in `ui/panels.slint` | Anzeige oben rechts | – |

- **Speicher:** Im Speicher ist immer nur eine Seite, gerendert in Kacheln von 2048 × 2048 Pixeln. Bis 48 Millionen Pixel (Legal bei 600 dpi hat 43) geht sie am Stück an den Drucker, größere wie A3 in Streifen.
- **Ausrichtung:** `ResetDCW` vor jeder Seite, deren Format wechselt. Papiergröße und Ränder fragt Blatt danach neu ab.
- **Dialog:** Er läuft auf einem eigenen Thread, der mit ihm endet. Windows koppelt diesen Thread an den des Fensters; würde er weiterarbeiten, hinge das Fenster.
- **Abbruch:** `AbortDoc`, sobald der Auftrag vor seinem Ende fallen gelassen wird, ob durch „Cancel“ oder einen Fehler. Nach PDF gedruckt bleibt eine leere Datei mit dem gewählten Namen zurück; Windows hat sie vorher angelegt.
- **Eine Seite, die sich nicht zeichnen lässt,** bleibt ganz oder teilweise weiß und wird am Ende genannt. Lässt sich gar keine zeichnen, wird nichts gedruckt.
- **Andere Systeme:** `Printer` ist ein Trait mit vier Funktionen. Für CUPS fehlen eine Umsetzung davon und ein Dialog.

## Messwerte

Core i9-12900KF, RTX 5090, 2560×1440, 100 % Skalierung, Fenster 1000×900 Pixel, Release-Build mit LTO. Der Rechner ist ein anderer als in den übrigen Dokumenten, die Werte sind nur untereinander vergleichbar. „Vorher“ ist `19a66d2`, beide Programme abwechselnd.

### Start, Scrollen, Zoomen

Median, in Klammern kleinster und größter Wert.

| | vorher | nachher | Läufe |
| --- | --- | --- | --- |
| `--startup`, `text-100`: erstes Bild, scharf | 154 ms (151–159) | 152 ms (151–157) | je 11 |
| Fenster sichtbar | 166 ms (162–170) | 164 ms (162–170) | |
| Speicher, privat | 104 MB (103–105) | 104 MB (103–105) | |
| `--startup`, `irs-p17-2023`: erstes Bild, scharf | 152 ms (149–157) | 151 ms (149–158) | je 11 |
| Fenster sichtbar | 164 ms (159–169) | 163 ms (160–169) | |
| `--bench`, `text-100`, alle Phasen | 232–241 Bilder/s, 0 verpasst | 232–241 Bilder/s, 0–1 verpasst | je 6 |
| Mittlere Arbeit je Bild | 0,25–0,28 ms | 0,26–0,28 ms | |
| Speicher am Ende | 400 MB (399–401) | 400 MB (399–401) | |
| `--bench`, `irs-p17-2023`, alle Phasen | 233–241 Bilder/s, 0 verpasst | 233–242 Bilder/s, 0 verpasst | je 2 |
| Mittlere Arbeit je Bild | 0,25–0,27 ms | 0,24–0,28 ms | |
| Speicher am Ende | 428 MB (426–430) | 430 MB (429–431) | |
| `--bench-zoom`, `irs-p17-2023`: scharf nach | 12 ms (9–13) | 12 ms (9–13) | je 4 |
| `--bench-zoom`: verpasst | 1 | 1 (1–2) | |

- **Streuung:** Bei `text-100` steigt die Arbeit je Bild manchmal mitten im Lauf von 0,25 auf rund 0,36 ms und bleibt dann so. In zwei von sechs Läufen der neuen Fassung war das von Anfang an so, in zwei der alten erst in den letzten beiden Phasen. Vermutlich wechselt der Prozess auf die langsameren Kerne dieses Prozessors; nachgewiesen ist das nicht. Auf die Bildrate wirkt es sich nicht aus.

### Drucken

Aus der laufenden App über Menü und Dialog nach „Microsoft Print to PDF“, 600 dpi, A4:

| Dokument | Seiten | bis zur letzten Seite | Abschluss durch Windows | Datei |
| --- | --- | --- | --- | --- |
| Zehn Formate gemischt | 10 | 3,5 s | 1,8 s | 6 MB |
| `irs-p17-2023`, Bereich 1–60 | 60 | 20 s | 7 s | 151 MB |
| `irs-p17-2023`, ganz | 142 | 47 s | 19 s | 344 MB |

Beim ganzen Dokument wurde im Fenster ununterbrochen gescrollt und gezoomt. Es antwortete dabei nach höchstens 32 ms, sonst nach höchstens 6 ms.

**Speicher** (privat, Höchstwert):

| | Seiten | Speicher |
| --- | --- | --- |
| Nur der Druck, farbige Flächen | 5 | 163 MB |
| | 40 | 164 MB |
| Nur der Druck, Hoch- und Querformat im Wechsel | 4 | 163 MB |
| | 36 | 165 MB |
| Nur der Druck, `ncaa` (viele Bilder) | 5 | 188 MB |
| | 20 | 251 MB |
| Nur der Druck, eine Testseite mit vollflächigen Bildern je Format | 1 | 298 MB |
| | 8 | 568 MB |
| Blatt mit `irs-p17-2023`, ohne Druck | – | 144 MB |
| Blatt beim Drucken, 40 s lang | etwa 100 | 418 MB |
| Blatt beim Scrollen und Zoomen, 30 s lang, ohne Druck | – | 763 MB |
| Beides zugleich | 142 | 1.113 MB |

- **Der Druck wächst nicht mit der Länge des Dokuments**, wohl aber mit dem, was auf einer Seite liegt. Eine A4-Seite bei 600 dpi hat 35 Millionen Pixel, in Farbe sind das 104 MB. Den Rest belegen dekodierte Bilder und das Drucksystem von Windows.
- **Beides zugleich** ist etwa die Summe: Der Kachel-Cache der Ansicht und der Druck teilen sich nichts.

Nachmessen, ohne Dialog (nennt die Zeit; ein vorhandenes `aus.pdf` wird ersetzt):

```powershell
cargo run --release -p blatt-print --example to-pdf -- ein.pdf aus.pdf 1 20
```

## Pixeltest

Alle drei Durchläufe zeigen das Richtige: 0 falsche von 40.447 Bildern.

Beim Bau des Druckens meldete der Test auf diesem Rechner noch einen Fehler, auch mit dem Stand davor: Das Ziel eines Links war in zu wenigen Bildern zu sehen. Das lag am Ablauf des Tests und ist behoben, siehe [links.md](links.md#pixeltest).

## Geprüft

Bis auf drei Testseiten auf Papier lief alles mit „Microsoft Print to PDF“; die Ergebnisse wurden gerendert und angesehen.

- **Tests ohne Drucker** (34): Seitenbereiche, auch rückwärts und über das Ende hinaus; Kopien, sortiert oder nicht, und leere Rückseiten; Einpassen in alle Formate mit ungleichen Rändern; Drehung in der PDF und auf dem Papier; Streifen und Kacheln ohne Lücken; Graustufen und Farbe; Abbruch an verschiedenen Seiten; Fehler des Druckers bei jedem Schritt; Seiten, die sich nicht zeichnen lassen; ein Dokument, das sich nicht öffnen lässt
- **Tests mit „Microsoft Print to PDF“**, nur auf Anforderung: acht Seiten aller Formate und Drehungen, als PDF zurückgelesen und an ihren Ecken geprüft; ein abgebrochener Auftrag hinterlässt kein Dokument; Kopien bleiben dem Programm überlassen

```powershell
cargo test --release -p blatt-print -- --ignored
```

- **In der laufenden App**, über UI Automation und Fensternachrichten: Strg+P, beide Menüeinträge, Seitenbereich; ein kurzes, ein langes und ein Dokument mit zehn Formaten und Drehungen; Abbrechen im Dialog, bei der Frage nach der Datei und mitten im Druck (nach 0,2 s zu Ende); zweiter Druck währenddessen; Scrollen und Zoomen währenddessen; eine andere Datei öffnen, während gedruckt wird; Fenster schließen und „Quit“ mitten im Druck (Blatt beendet sich nach der letzten Seite, bei Abbruch sofort); eine Zieldatei, die ein anderes Programm geöffnet hält (Meldung, die Datei bleibt unverändert)
- **Dokument statt Ansicht:** Vier Seiten, einmal mit angezeigten Suchtreffern, einmal mit ausgewähltem Text und einmal ohne beides gedruckt, alle im dunklen Aussehen: Die Ergebnisse sind Pixel für Pixel gleich.
- **Druckverbot:** zwei gesperrte Dateien des Korpus mit Strg+P und beiden Menüeinträgen; Dateien, die das Drucken erlauben, öffnen den Dialog wie bisher. Zu Ende gedruckt wurde danach nichts mehr, der Weg ab dem Dialog ist derselbe geblieben.
- **Aussehen:** dunkel; hell mit einer Wegwerf-Variante, die das helle Aussehen erzwingt
- **Auf Papier**, mit einem HP Smart Tank 7300 über WLAN: A4 hoch mit Farbfeldern, Graustufen, Schrift ab 5 pt und Linien ab 0,1 pt, A4 quer mit `/Rotate` und eine vergrößerte A5-Seite, ein Exemplar, einseitig. Ein eigenes kleines Programm hat sie über `blatt-print` gedruckt, ohne die App und ihren Dialog. Nach 2,7 s waren die drei Seiten übergeben. Mit bloßem Auge angesehen sind sie richtig.
- **Ränder:** Der HP meldet ringsum 3 mm bei 600 dpi. Eine A4-Seite wird darauf mit 97,2 % ihrer Größe gedruckt, genau in der Mitte. Auf dem Papier war der Rand links etwas schmaler als rechts. Das kommt vermutlich vom Einzug des Papiers; nachgemessen ist es nicht.
- **Ohne die Windows-Teile** übersetzt der Code. Dafür wurden sie in einer Kopie unter Windows abgeschaltet; auf Linux oder macOS selbst wurde nichts übersetzt oder ausprobiert.

## Bekannte Lücken

**Nicht geprüft**

- **Mehr auf Papier.** Offen sind der Weg über den Dialog mit einem echten Drucker, beidseitiger Druck, Kopien durch den Drucker, lange Dokumente, andere Drucker und die Größe der Aufträge bei älteren Treibern.
- **Ein Drucker, der mitten im Druck verschwindet**, und eine Seite, an der hayro scheitert: Beides ist nur im Test nachgestellt.
- Windows 10 und dessen älterer Dialog

**Fehlt**

- Linux und macOS
- Drucken in tatsächlicher Größe; jede Seite wird eingepasst.
- Vorschau, mehrere Seiten auf einem Blatt, Broschüre
- Einstellungen wie Drucker und beidseitig merkt sich Blatt nicht. Jeder Dialog beginnt mit den Vorgaben von Windows.
- Aufheben lässt sich ein Auftrag nur bis zur letzten Seite; danach hilft die Druckerwarteschlange.

**Aufgefallen**

- **Standarddrucker:** Verwaltet Windows ihn selbst, wird es der zuletzt benutzte Drucker. Das gilt auch für die Tests oben.
- „Microsoft Print to PDF“ speichert farbige Seiten als JPEG.
- Beim Ansehen der Ergebnisse ließ hayro in einem stark verkleinerten großen Bild einen Teil einer Textzeile weg. Der Druck selbst ist richtig: Vergrößert und mit dem PDF-Renderer von Windows ist die Zeile vollständig.
