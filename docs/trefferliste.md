# Trefferliste

Stand: 24. Dezember 2026 · nach Schritt 7 aus dem [Fahrplan](fahrplan.md)

Die Seitenleiste von `crates/blatt-app` hat jetzt einen dritten Reiter, „Matches“. Er zeigt alle Treffer der laufenden Suche in der Reihenfolge des Dokuments, je Treffer zwei Zeilen Text und die Seite.

Kurzfassung: Die Liste scrollt mit 120 Bildern pro Sekunde, auch bei 684.633 Treffern und quer durch per Scrollbalken. Nach einem Sprung an eine andere Stelle der Liste ist der Text aller Zeilen nach 8 bis 17 ms da. Start, Suche, Scrollen und Zoomen sind mit geschlossener Liste so schnell wie vorher.

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Liste zeigen und die Tastatur dorthin bringen | Strg+Umschalt+F; noch einmal schließt sie und führt zurück ins Suchfeld |
| Liste zeigen, ohne das Suchfeld zu verlassen | Schaltfläche „List all matches“ in der Suchleiste, oder der Reiter |
| Zu einem Treffer springen | Klick, Enter, Leertaste |
| In der Liste bewegen | Pfeil hoch/runter, Bild auf/ab, Pos1/Ende; Mausrad, Scrollbalken |
| Zurück an die Stelle vor dem Sprung | Alt+Pfeil links |
| Suche und Liste schließen | Esc |

- **Aktueller Treffer:** Er ist hervorgehoben. Nach F3 oder Enter im Suchfeld scrollt die Liste nur so weit, dass er mit einer Zeile Abstand zu sehen ist. Ein Klick verschiebt die Liste gar nicht, außer die Zeile war angeschnitten.
- **Pfeiltasten** bewegen wie in der Gliederung nur die Auswahl. Erst Enter springt.
- **Zeilen:** Der Treffer steht fett in seinem Text und beginnt immer in der ersten oder zweiten Zeile, wie schmal die Leiste auch ist. Rechts steht die Seite, mit ihrem Namen, falls das Dokument Namen hat.
- **Kopfzeile:** „1,234 matches on 56 pages“, während der Suche „312 matches so far …“.
- **Ohne Liste** steht dort, warum: „Press Ctrl+F and type to list all matches here.“, „Searching …“, „No matches“ oder einer der beiden Hinweise auf unlesbaren und fehlenden Text, die auch die Suchleiste zeigt.
- **Schmale Leiste:** Unter 236 Pixeln zeigen die drei Reiter Symbole statt Text.

### Wann die Liste von selbst kommt

- **Leiste geschlossen:** nie. Die Seiten sollen sich nicht verschieben, nur weil jemand sucht.
- **Leiste offen:** beim ersten Buchstaben einer Suche. Die Seiten bleiben dabei stehen. Wer in dieser Suche zu einem anderen Reiter wechselt, wird nicht noch einmal gestört.
- **Ende der Suche:** Die Liste geht mit der Suche. Danach ist die Leiste wieder so wie vorher: geschlossen, oder mit Gliederung oder Miniaturen. Dasselbe steht in `settings.txt`, wenn Blatt mit offener Liste beendet wird. Der nächste Start zeigt also nie eine leere Liste.

### Esc

Die Reihenfolge bleibt: lange Kopie, Auswahl, Suche. Die Liste gehört zur Suche, ein Druck schließt beide. Ist die Tastatur in der Liste, gilt dasselbe wie im Suchfeld: Esc schließt die Suche und die Auswahl bleibt.

### Zurück und vor

Ein Sprung aus der Liste zählt für Alt+Pfeil links, F3 weiterhin nicht. F3 geht Schritt für Schritt und würde die 100 Stellen schnell füllen. Die Liste führt dagegen wie Gliederung und Miniaturen mit einem Klick quer durchs Dokument. Ist der Treffer schon zu sehen, bewegt sich nichts, und es wird auch keine Stelle vermerkt.

## Warum so

**Keine Seitenüberschriften.** Bei häufigen Wörtern stehen hunderte Treffer auf einer Seite, die Überschrift wäre meist nicht zu sehen. Bei seltenen hat fast jede Seite nur einen, die Überschrift kostete dann so viel Platz wie der Treffer. Die Seite an jeder Zeile stimmt immer. Außerdem sind so alle Zeilen gleich hoch, und welcher Treffer in welcher Zeile steht, lässt sich ausrechnen statt nachsehen.

**Zwei Zeilen Text.** Bei 240 Pixeln Breite passen in eine Zeile rund 26 Zeichen, das reicht oft nicht, um einen Treffer einzuordnen.

**Text erst lesen, wenn die Zeile zu sehen ist.** Der behaltene Suchtext ist gefaltet, der Ausschnitt braucht aber die Zeichen der Seite. Beide Wege im Vergleich, Release-Build:

| | beim Suchen mitnehmen | erst für sichtbare Zeilen lesen |
| --- | --- | --- |
| Erste Suche | rund 0,1 ms je Seite mehr, das sind 2 bis 3 % | unverändert |
| Speicher, Haushaltsanhang | rund 13 MB mehr, für jede Seite | höchstens 4 MB |
| Text nach einem Sprung | sofort | nach 8 ms bei häufigen, 17 ms bei seltenen Wörtern |
| Seiten über der 128-MB-Grenze des Suchtexts | müssten trotzdem nachgelesen werden | kein Sonderfall |

Zwei Bilder Wartezeit fallen kaum auf, eine langsamere erste Suche träfe dagegen auch alle, die die Liste nie öffnen. Die linke Spalte ist aus Messungen einzelner Seiten hochgerechnet, nicht gebaut.

## Ausschnitt

`PageText::matched` in `blatt-text` macht aus einer Seite eine einzige Textzeile und merkt sich, wo darin die Treffer stehen. Es sucht mit demselben Code wie die Suche, der n-te Treffer ist also in beiden derselbe. Wo Wörter und Zeilen enden, entscheidet ebenfalls die Suche (`Folded`).

- **Zeichen wie auf der Seite:** Großbuchstaben, Umlaute, Anführungszeichen. Ligaturen sind schon beim Lesen der Seite aufgelöst.
- **Trennung am Zeilenende:** „Silben- / trennung“ wird zu „Silbentrennung“. Vor einem Großbuchstaben oder einer Ziffer bleibt der Strich („Binde-Strich“, „COVID-19“), ebenso, wenn die Suche selbst einen enthält und dort trifft.
- **Unlesbares:** Zeichen ohne Bedeutung, Steuerzeichen und Zeichen aus Symbolschriften werden zu einem einzigen „�“, egal wie viele es sind. Unsichtbare Zeichen, die die Schreibrichtung umkehren, fallen weg.
- **Punktlinien** wie in Inhaltsverzeichnissen werden zu einem „…“.
- **Zuschnitt:** `snippet.rs` schätzt die Breite der Zeichen und schneidet an Wortgrenzen. Vor dem Treffer steht höchstens 60 % einer Zeile. Umbrechen und abschneiden darf danach nur noch die Oberfläche, die Schätzung muss also nicht genau sein.

**Warum der Strich hier wegfällt und beim Kopieren nicht:** In acht Dateien des Korpus (höchstens rund 160 Seiten je Datei) endet eine Zeile 6.363 Mal mit Strich und die nächste beginnt klein. In 5.826 Fällen kommt das Wort ohne Strich auch sonst in der Datei vor, in 41 nur mit Strich. Weglassen ist also fast immer richtig. In einer Vorschau ist ein seltenes „longterm“ zu verschmerzen, in einer Kopie wäre es ein Fehler im Text.

## Aufbau

| Modul | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `blatt-text`, `context` | `MatchedText`: lesbarer Text einer Seite mit den Treffern | nein |
| `counts` | Treffer je Seite zählen, Zeile ↔ Treffer | nein |
| `snippet` | Ausschnitt für eine Zeile | nein |
| `match_texts` | Threads, die den Text der sichtbaren Zeilen lesen | nein |
| `match_list` | Zeilen, Scrollen, Tastatur, fehlender Text | Modell |
| `app/matches` | wann der Reiter kommt und geht, Sprung | ja |
| `requests`, `near_pages` | Aufträge an Lese-Threads und Speicher für Seiten nahe der Ansicht; vorher Teil von `page_texts` | nein |

- **Zeile ↔ Treffer:** `Counts` hält Teilsummen über die Seiten (Fenwick-Baum). Ein Ergebnis eintragen, die Zeile eines Treffers und den Treffer einer Zeile finden kostet je rund ein Dutzend Schritte, auch bei 5.000 Seiten und einer Million Treffern. Nichts auf dem UI-Thread geht die Treffer durch. „3 of 17“ in der Suchleiste rechnet jetzt auch so.
- **Nur sichtbare Zeilen** gibt es im Fenster, wie in den anderen Listen (`list`, `rows`).
- **Neue Treffer beim Scrollen:** Seiten kommen in beliebiger Reihenfolge an. Kommen Zeilen oberhalb dazu, rückt die Liste um genau so viele weiter. Fest bleibt die Zeile unter der Maus, sonst die oberste. Ein Klick gilt dem Treffer, der zu sehen war, auch wenn inzwischen andere dazugekommen sind.
- **Fehlender Text:** Die Zeile ist von Anfang an gleich hoch und zeigt ihre Seite, der Text erscheint darin.
- **Alte Suche:** Jeder Text trägt die Nummer seiner Suche und seines Dokuments. Passt sie nicht, wird er verworfen. Eine neue Suche leert die Liste samt Texten.
- **Speicher:** höchstens 4 MB Text je Dokument, das sind rund 150 der dichtesten Seiten. Was am weitesten von der Ansicht entfernt ist, geht zuerst.
- **Lesen:** drei Threads, die erst mit der ersten Anfrage entstehen. Mit einem dauerte es bei einem seltenen Wort 33 statt 17 ms, bis alle Zeilen Text hatten. Zuerst die Seiten im Bild, dann je eine Ansicht darunter und darüber. Jede neue Ansicht ersetzt die Aufträge der vorigen, beim Ziehen quer durch die Liste staut sich also nichts.
- **Zugänglichkeit:** Reiter, Liste und Zeilen haben Rollen, Namen, Nummer und Auswahl wie die anderen Listen. Der Name einer Zeile ist „Page 12: …“ mit dem ganzen Ausschnitt, die Anzahl der Einträge ist die der Treffer.

## Messwerte

Ryzen 5 2600X, RX 580, 2560×1440 bei 120 Hz, 125 % Skalierung, maximiertes Fenster, Release-Build mit LTO. „Vorher“ ist `5ad8985`, beide Programme abwechselnd. Median, in Klammern kleinster und größter Wert.

### Vergleich mit vorher, Liste geschlossen

| | `irs-p17-2023` vorher | nachher | Haushaltsanhang vorher | nachher |
| --- | --- | --- | --- | --- |
| Erstes Bild, scharf (9 Läufe) | 242 ms (238–319) | 242 ms (232–254) | 239 ms (230–261) | 245 ms (236–261) |
| Fenster sichtbar | 267 ms (262–360) | 268 ms (254–278) | 264 ms (247–289) | 269 ms (257–283) |
| Privater Speicher nach dem Start | 166 MB | 166 MB | 172 MB | 172 MB |
| Erste Suche, erster Treffer (7 Läufe) | 18 ms (17–19) | 18 ms (17–19) | 10 ms (9–10) | 10 ms (9–10) |
| Erste Suche, alle Seiten | 148 ms (141–157) | 149 ms (140–149) | 1.016 ms (1.007–1.066) | 1.016 ms (1.007–1.124) |
| Weitere Suchen, alle Seiten | 16–17 ms | 8–17 ms | 17–25 ms | 17–25 ms |
| „program“ getippt, fertig nach dem letzten Buchstaben (5 Läufe) | 16 ms (8–17) | 16 ms (8–17) | 141 ms (133–150) | 141 ms (133–158) |
| Privater Speicher nach sieben Suchen | 238 MB | 238 MB | 385 MB | 385 MB |

Die 6 ms beim Start des Haushaltsanhangs liegen in der Streuung: Aus den Suchläufen derselben Reihe kommen für den Start 232 und 237 ms, Spanne 222 bis 245.

- **`--bench-find`** (je 3 Läufe): in allen Phasen 118,8 bis 121,1 Bilder/s, vorher und nachher gleichauf, mittlere Arbeit höchstens 0,14 ms auseinander.
- **`--bench`** (je 2 Läufe): 119,2 bis 120,1 Bilder/s, höchstens ein verpasstes Bild je Phase wie vorher, mittlere Arbeit höchstens 0,06 ms auseinander.
- **`--bench-zoom`** (2 Läufe, `irs-p17-2023`): scharf nach 24 statt 23,5 ms, je 5 verpasste Bilder.

### Die Liste

`--bench-matches`, je 3 Läufe. „Verpasst“ sind Bilder über 12,5 ms, „Arbeit“ ist die Rechenzeit des UI-Threads je Bild.

| Haushaltsanhang | Bilder/s | verpasst | Arbeit, Mittel | Arbeit, längste |
| --- | --- | --- | --- | --- |
| Erste Suche läuft, F3 und Scrollen in der Liste | 118,4 | 2 (2–5) | 2,3 ms | 10,2 ms |
| „secretary“ (1.357 Treffer auf 377 Seiten): springen | 120,2 | 0 | 1,5 ms | 3,9 ms |
| scrollen | 120,0 | 0 | 1,3 ms | 1,8 ms |
| schnell scrollen, 12.500 Pixel/s | 120,0 | 0 | 1,7 ms | 2,2 ms |
| Scrollbalken in 2 s quer durch | 119,5 | 2 (2–2) | 1,8 ms | 7,5 ms |
| „e“ (684.633 Treffer): springen | 120,1 | 0 | 1,5 ms | 3,4 ms |
| scrollen | 120,0 | 0 | 1,3 ms | 1,8 ms |
| schnell scrollen | 120,0 | 0 | 1,6 ms | 2,1 ms |
| Scrollbalken in 2 s quer durch | 119,9 | 0 (0–1) | 1,8 ms | 3,2 ms |
| F3 mit offener Liste | 120,2 | 0 | 1,4 ms | 2,8 ms |
| Scrollen im Dokument neben der Liste | 120,0 | 0 | 1,3 ms | 2,4 ms |

`irs-p17-2023` liegt gleichauf (119,4 bis 120,4 Bilder/s, höchstens 3 verpasst). Die zwei verpassten Bilder in der Phase „quer durch“ bei „secretary“ fallen auf den Beginn der nächsten Suche, die noch in dieser Phase startet und die Ansicht im Dokument springen lässt.

**Bis alle Zeilen im Bild Text haben**, Haushaltsanhang:

| | Median | höchstens |
| --- | --- | --- |
| Sprung in der Liste, „e“ | 8,4 ms | 12,8 ms |
| Sprung in der Liste, „secretary“ | 16,6 ms | 21,2 ms |
| Liste öffnet sich mit der ersten Suche | 22 ms | 22,7 ms |
| Scrollbalken quer durch, „secretary“ | 17 ms | 100 ms |
| Scrollbalken quer durch, „e“ | 158 ms | 167 ms |

Beim langsamen Scrollen fehlte nie Text, weil je eine Ansicht darüber und darunter mitgelesen wird. Wer den Balken zieht, sieht die Seitenzahlen sofort und den Text spätestens nach einem Sechstel einer Sekunde.

- **Erste Suche mit offener Liste**, in der gleichzeitig gescrollt und weitergeschaltet wird: 1.130 statt 1.108 ms im Haushaltsanhang, 151 statt 148 ms bei `irs-p17-2023` (6 Läufe, ohne LTO), also rund 2 % länger. Der erste Treffer kommt gleich schnell.
- **Speicher:** Der Text der Zeilen belegte höchstens 3,3 MB. Am Ende des Ablaufs waren es 540 MB privat im Haushaltsanhang und 406 MB bei `irs-p17-2023`, beide einschließlich der Kacheln.
- **Mehr Arbeit je Bild:** Mit offener Liste kostet ein Bild im Mittel 1,3 statt 0,5 ms. Davon entfallen rund 0,1 ms auf die Zeilen selbst, der Rest vermutlich auf das Zeichnen des Texts.

## Pixeltest

Der Ablauf öffnet jetzt auch die Trefferliste, scrollt darin, springt aus ihr und scrollt und zoomt daneben. Der Text der Liste wird nicht verglichen, das Dokument daneben schon. Der Test schlägt fehl, wenn die Liste nie zu sehen war (Zeile `LISTS`).

Ergebnis: kein falsches Bild in allen drei Durchläufen. Der letzte hatte 3.796 Bilder, in 264 davon war die Liste zu sehen. Der Test dauert jetzt 167 Sekunden.

## Geprüft

- **Tests:** Trennungen, Umlaute, Chinesisch, unlesbare und unsichtbare Zeichen, Punktlinien; Zuschnitt bei schmalen Zeilen, langen Wörtern und langen Treffern; Zeilen bleiben stehen, wenn darüber neue dazukommen, auch unter der Maus; Tastatur; Text einer alten Suche wird verworfen
- **Korpus:** 351.439 Treffer auf 664 Seiten aus 95 Dateien. Anzahl und Reihenfolge stimmen mit der Suche überein, und jeder hervorgehobene Text ist der gesuchte (verglichen ohne Satzzeichen und Leerzeichen).
- **Im Fenster, über Fensternachrichten:** alle Eingaben oben, Leiste mit 160, 240 und 480 Pixeln, Ziehen der Breite, kleinstes Fenster, laufende Suche, Scrollen während die erste Suche Treffer oberhalb einfügt, sehr viele und keine Treffer, Scan ohne Text, unlesbarer Text, anderes Dokument bei offener Liste, `settings.txt` nach dem Schließen mit offener Liste, helles und dunkles Aussehen, einmal mit dem Software-Renderer
- **Zugänglichkeit:** Rollen, Namen und Auswahl in der UI-Automation-Struktur

## Bekannte Lücken

- Ein seltenes Wort mit echtem Bindestrich am Zeilenende erscheint in der Vorschau ohne ihn („longterm“).
- Arabisch und Hebräisch: Es gelten die Grenzen von [`blatt-text`](spike-text.md). Im Fenster geprüft ist das nicht, ebenso wenig senkrechter und gedrehter Text; dort steht in der Vorschau die Reihenfolge der Datei.
- Bei Tabellen und Spalten folgt die Vorschau der Reihenfolge in der Datei, der Text um den Treffer kann also von einer anderen Stelle der Seite stammen.
- Steht die ausgewählte Zeile genau am oberen Rand der Liste, fehlen ihrem Rahmen dort zwei Pixel, wie in der Gliederung.
- Doppelt gedruckter Text ergibt zwei Zeilen, weil auch die Suche ihn zweimal findet.
- Nicht geprüft: ein echter Screenreader, Touchpad und Touchscreen, mehrere Bildschirme mit verschiedener Skalierung, Linux und macOS.

## Nachmessen

```powershell
cargo run --release -p blatt-app --features bench -- --bench-matches datei.pdf
```

