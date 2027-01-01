# Text auswählen und kopieren

Stand: 23. Dezember 2026 · nach Schritt 7 aus dem [Fahrplan](fahrplan.md)

In `crates/blatt-app` lässt sich Text jetzt mit Maus und Tastatur auswählen und kopieren, auch über Seiten hinweg und das ganze Dokument auf einmal.

Kurzfassung: Scrollen bleibt bei 120 Bildern pro Sekunde, auch wenn alle 1.298 Seiten des Haushaltsanhangs ausgewählt sind. Start, Scrollen und Zoomen ohne Auswahl sind so schnell wie vorher. Der Text einer Seite ist meist nach 7 bis 16 ms da. Den ganzen Haushaltsanhang zu kopieren dauert rund eine Sekunde, ohne das Fenster aufzuhalten.

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Auswählen | mit der Maus ziehen |
| Wort, Zeile | Doppelklick, Dreifachklick; weiterziehen erweitert um ganze Wörter oder Zeilen |
| Auswahl erweitern | Umschalt+Klick |
| Weiter als die Ansicht | über den Rand ziehen; je weiter draußen, desto schneller |
| Alles auswählen | Strg+A, Kontextmenü, Menü |
| Kopieren | Strg+C, Kontextmenü, Menü |
| Auswahl aufheben | Klick, Esc |

- **Neben dem Text** gilt die nächste Stelle: neben einer Zeile deren Anfang oder Ende, zwischen zwei Zeilen die nähere. Neben der kurzen letzten Zeile eines Absatzes gilt diese Zeile, auch wenn die nächste Spalte näher ist.
- **Rand:** Im maximierten Fenster kommt die Maus nicht weiter als bis zum Rand. Deshalb zählen schon die äußeren 12 Pixel der Ansicht als draußen, außer wenn dort gedrückt wurde.
- **Esc** macht eines nach dem anderen: Es bricht eine angezeigte lange Kopie ab, sonst hebt es die Auswahl auf, sonst schließt es die Suche. Davor kommen noch das Schreiben einer Notiz, eine ausgewählte Notiz oder Markierung, das Werkzeug in der Hand und ausgewählte Seiten dran, siehe [text-markieren.md](text-markieren.md#bedienung). Steht der Cursor im Suchfeld, schließt Esc die Suche und die Auswahl bleibt.
- **In Textfeldern** (Suche, Seitenzahl) wirken Strg+A und Strg+C auf das Feld.
- **Rechtsklick** ändert die Auswahl nicht. Die Menütaste öffnet das Kontextmenü ebenfalls.
- Die Auswahl bleibt beim Scrollen, Zoomen und Suchen. Sie verschwindet mit dem Dokument.
- Der Mauszeiger ist über Text ein Textcursor, auch über der Lücke zwischen zwei Wörtern, nicht über der zwischen zwei Spalten.

## Was kopiert wird

- Die Reihenfolge ist die von [`PageText`](spike-text.md), also die des Inhaltsstroms. Je Zeile der Seite eine Zeile, zwischen Wörtern ein Leerzeichen, zwischen Seiten ein Zeilenumbruch. Seiten ohne Text hinterlassen keine Leerzeile. Unter Windows enden Zeilen mit CR LF.
- **Weicher Trennstrich am Zeilenende:** Er verbindet das Wort, und der Umbruch folgt danach: „die Silben¬ / trennung hilft“ wird zu „die Silbentrennung / hilft“. Mitten in der Zeile wird er zu einem gewöhnlichen Strich, weil er dort zu sehen ist.
- **Gewöhnlicher Strich am Zeilenende:** Strich und Umbruch bleiben. Der Datei ist nicht anzusehen, ob er zum Wort gehört („well-known“) oder nur trennt. Wegzulassen, was auf der Seite steht, wäre der schlimmere Fehler. Der Preis: Fast alle PDFs des Korpus trennen mit gewöhnlichen Strichen, in 40 Seiten von `irs-p17-2023` stehen 886 davon am Zeilenende. Diese Wörter bleiben in der Kopie getrennt.
- **Unlesbare Zeichen**, die die Schrift nicht benennt, werden zu U+FFFD. Machen sie mehr als die Hälfte aus, sagt das ein Hinweis. Steuerzeichen zählen dazu; eine Null würde sonst den Text in der Zwischenablage abschneiden.

Hinweise erscheinen unten im Dokument und verschwinden nach fünf Sekunden: [Kopierverbot](#kopierverbot), kein Text zum Kopieren, unlesbarer Text, nicht lesbare Seiten, Zwischenablage belegt. Dauert das Kopieren länger als 300 ms, steht dort die Zahl der Seiten und dass Esc abbricht.

## Aufbau

| Modul | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `blatt-text`, `select` | `SelectableText`: nächste Stelle, Wort, Zeile, Flächen, Text zum Kopieren | nein |
| `selection` | was ausgewählt ist, Klicks zählen, Flächen der sichtbaren Seiten | nein |
| `edge_scroll` | Tempo beim Ziehen über den Rand | nein |
| `page_texts` | Thread, der sichtbare Seiten liest, und Speicher dafür | nein |
| `copy` | Kopieren im Hintergrund, Zwischenablage | nein |
| `app/select` | verbindet das mit Fenster, Maus und Tasten | ja |
| `highlights`, `strips` | zeichnen Auswahl und Treffer | ja |

**Woher der Text kommt.** Der behaltene Suchtext ist gefaltet und kennt die ursprünglichen Zeichen nicht. Für die Auswahl liest deshalb ein eigener Thread die Seiten im Bild, sobald die Ansicht scharf ist und 100 ms ruht. Seiten, die nur vorbeiziehen, bleiben ungelesen: In einer ersten Fassung wurden auch sie gelesen, dabei gab es beim Scrollen einzelne Bilder mit bis zu 34 ms. Der vorhandene Text-Thread taugt dafür nicht, er ist während einer Suche beschäftigt. Beide teilen sich das geöffnete Dokument (`text::Source`), es wird also kein drittes Mal geparst. Beim Start wartet das Lesen, bis das Fenster steht. Beim Ziehen und in ausgewählten Seiten wird sofort gelesen, auch die Nachbarseiten.

**Speicher.** Höchstens 16 MB je Dokument, das sind rund 35 dichte Seiten. Was am weitesten vom Bild entfernt ist, geht zuerst; Seiten im Bild bleiben immer.

**Ziehen, bevor der Text da ist.** Druck und Zeiger werden als Stellen auf dem Papier gemerkt und umgerechnet, sobald der Text ankommt. Es geht nichts verloren, auch wenn die Taste schon wieder oben ist; die Hervorhebung erscheint nur später.

**Stelle finden.** `PageText::char_at` prüft alle Zeichen und findet neben dem Text nichts. `SelectableText` fasst Zeilen zu Blöcken zusammen, sucht erst den nächsten Block, darin die Zeile, darin das Zeichen. Gerechnet wird entlang der Zeile, gedrehter, senkrechter und schräger Text geht also genauso. Release-Build, Mittel und höchster Wert einer Seite, 1.600 Punkte je Seite:

| Datei | Zeichen je Seite | Zeilen | nächste Stelle | `char_at` | Seite vorbereiten | alle Flächen | Speicher |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Haushaltsanhang | 9.621 | 357 | 3,6 / 6,4 µs | 13,2 / 18,2 µs | 27 / 39 µs | 21 / 47 µs | 443 / 560 KB |
| `irs-p17-2023` | 6.727 | 189 | 0,9 / 1,2 µs | 11,7 / 15,9 µs | 15 / 34 µs | 12 / 19 µs | 302 / 389 KB |
| `commons-ladies-home-journal-1890` | 14.003 | 441 | 1,6 / 2,8 µs | 15,6 / 20,3 µs | 55 / 74 µs | 160 / 227 µs | 771 / 1.041 KB |

Bei 1.000 Mausmeldungen je Sekunde wären das höchstens 0,6 % eines Kerns. Tatsächlich merkt sich die App nur die letzte Position und rechnet einmal je Bild.

**Hervorheben.** Suche und Auswahl benutzen dieselben Bausteine (`Layer`, `Marks`): Elemente in Anteilen der Seitengröße oder gemalte Streifen. Flächen der Auswahl überlappen nicht, sonst wären sie dort dunkler. Eine Textzeile bedeckt viel mehr als ein Treffer und kostet als Element mehr, deshalb wird schon ab einer Zeile je 65.536 Pixel gemalt, bei 100 % also ab etwa 20 Zeilen. Haushaltsanhang, alles ausgewählt, ohne LTO, ein Lauf je Wert: Bei 4.096 Pixeln wie bei der Suche kostet Scrollen bei 113 % im Mittel 1,9 ms je Bild, bei 65.536 Pixeln 0,6 ms.

**Kopieren.** Die Hälfte der Hardware-Threads, höchstens 8, liest Seiten aus einem gemeinsamen Zähler und behält nur deren Text. Auch die Zwischenablage wird dort beschrieben, weil Windows sie bis zu 25 ms lang verweigern kann. Eine neue Kopie, Esc oder ein anderes Dokument beendet die laufende. Mehr als 256 MB Text werden abgelehnt.

**Zwischenablage.** Slint bietet seine nur Textfeldern an, nicht dem Programm. `arboard` 3.7.0 steckt durch Slint schon in der Sperrdatei und wird jetzt direkt benutzt, ohne Bildunterstützung und ohne vorgefertigte Binärdateien.

**Links später.** Ein Klick auf einen Link ist ein Druck und Loslassen ohne ausgewählte Zeichen. `App::release` kennt beides: Ist `Selector::span` danach leer und war es ein einzelner Klick ohne Umschalt, kann dort der Link an der Stelle gesucht und geöffnet werden. Ziehen, das auf einem Link beginnt, wählt weiter Text aus. Der Mauszeiger kommt aus einer einzigen Abfrage (`text-at`), die dann drei statt zwei Antworten hat. Die Links einer Seite kann der Seiten-Thread gleich mitliefern.

## Messwerte

Ryzen 5 2600X, RX 580, 2560×1440 bei 120 Hz, 125 % Skalierung, maximiertes Fenster, Release-Build mit LTO, übrige Last höchstens 15 %. Median, in Klammern kleinster und größter Wert.

### Ohne Auswahl, im Vergleich

„Vorher“ ist `9c49f14`, beide Programme abwechselnd, `irs-p17-2023`.

| | vorher | nachher |
| --- | --- | --- |
| Erstes Bild, scharf (9 Läufe) | 290 ms (278–374) | 284 ms (282–295) |
| Fenster sichtbar | 315 ms (303–400) | 311 ms (305–318) |
| Privater Speicher nach dem Start | 166 MB | 166 MB |
| `--bench` (5 Läufe): Scrollen, 1,5 px/pt | 120 Bilder/s, 0 verpasst | 120 Bilder/s, 0 verpasst |
| Scrollen, 2,93 px/pt | 120 Bilder/s, 0 verpasst | 120 Bilder/s, 0 verpasst |
| Schnelles Scrollen | 120 Bilder/s, 1 verpasst (1–1) | 120 Bilder/s, 1 verpasst (0–1) |
| Mittlere Arbeit je Bild, alle Phasen | 0,4–0,6 ms | 0,5–0,6 ms |
| Privater Speicher am Ende | 446 MB (446–447) | 450 MB (449–451) |
| `--bench-zoom` (3 Läufe): scharf nach | 22–26 ms | 22–26 ms |
| dort verpasste Bilder | 4 (1–6) | 5 (3–6) |
| Privater Speicher nach 48 Stufen | 515 MB (506–517) | 518 MB (517–519) |

Das Programm ist von 22,2 auf 22,4 MB gewachsen (mit Feature `bench`).

### Mit Auswahl

`--bench-select`, je 3 Läufe. Es beginnt in der Mitte des Dokuments und meldet beim Ziehen 1.000 Mauspositionen je Sekunde. „Verpasst“ sind Bilder über 12,5 ms, „Arbeit“ ist die Rechenzeit des UI-Threads je Bild.

| Haushaltsanhang | Bilder/s | verpasst | Arbeit, Mittel | Arbeit, längste |
| --- | --- | --- | --- | --- |
| Scrollen ohne Auswahl | 120,1 | 0 | 0,5 ms | 1,1 ms |
| Ziehen bei 113 % | 119,9 | 0 | 0,7 ms | 3,9 ms |
| Ziehen bei 50 % | 120,0 | 0 | 0,5 ms | 1,6 ms |
| Ziehen bei 25 % | 119,8 | 1 (1–1) | 0,5 ms | 3,1 ms |
| Ziehen über den Rand | 120,1 | 0 | 0,7 ms | 3,4 ms |
| Alles ausgewählt, Scrollen | 120,0 | 0 | 0,6 ms | 1,4 ms |
| Alles ausgewählt, schnelles Scrollen | 119,5 | 2 (2–2) | 0,6 ms | 3,4 ms |
| Alles ausgewählt, 200 % | 119,6 | 2 (2–2) | 0,7 ms | 9,1 ms |
| 50 % | 120,4 | 0 | 0,5 ms | 1,6 ms |
| 25 % | 120,0 | 0 | 0,5 ms | 1,6 ms |
| 10 % | 120,0 | 0 (0–1) | 0,5 ms | 2,7 ms |
| Alles kopieren | 120,0 | 0 | 0,7 ms | 1,6 ms |
| Kopieren beim Scrollen | 119,9 | 0 (0–1) | 0,6 ms | 1,4 ms |

`irs-p17-2023` liegt überall gleichauf (119,5 bis 120,3 Bilder/s, höchstens 2 verpasst).

| | Haushaltsanhang | `irs-p17-2023` |
| --- | --- | --- |
| Alles kopieren, ohne Zwischenablage | 983 ms (979–984) | 83 ms (75–84) |
| Noch einmal | 942 ms (942–960) | 75 ms (75–75) |
| Privater Speicher vor und nach dem ersten Kopieren | 583 → 735 MB | 563 → 563 MB |
| Privater Speicher am Ende | 655 MB (627–661) | 532 MB (529–534) |

**Bis der Text einer Seite da ist**, vom Anfordern bis zur Ankunft auf dem UI-Thread, ein Lauf ohne LTO:

| | im Median | höchstens |
| --- | --- | --- |
| Haushaltsanhang, alles ausgewählt, Scrollen durch alle Zoomstufen (83 Mal) | 8,3 ms | 12,6 ms |
| Zeitung `commons-ladies-home-journal-1890` | 16 ms | 17 ms |

- **Drücken, während die Ansicht ruht:** Der Text ist schon da, die Hervorhebung folgt im nächsten Bild. Drückt man früher als 100 ms nach dem Scrollen, kommt sie ein bis zwei Bilder später.
- **Rechenzeit:** 2 bis 9 ms auf einem Hintergrund-Thread je angesehener Seite.
- **Speicher beim Kopieren:** Die 13,7 MB Text liegen kurz mehrfach vor, dazu kommen vermutlich die Schriften, die jeder der 6 Threads für sich lädt. Ein Teil davon bleibt danach belegt, wie nach einer Suche.
- **Nicht gemessen** ist, wie lange das Schreiben in die echte Zwischenablage dauert. Es läuft im Hintergrund.

## Pixeltest

Der Ablauf zieht jetzt bei drei Zoomstufen, auch über den Rand, klickt doppelt und dreifach und wählt alles aus, mit und ohne Treffer. Die erwarteten Flächen werden für jedes Bild neu aus der Auswahl berechnet. Der Test schlägt fehl, wenn Elemente, Streifen oder Bilder mit Treffern und Auswahl zugleich fehlen. Er dauert jetzt rund zwei Minuten.

Er hat einen Fehler gefunden, der schon vorher da war: Slint rundet mit 32 Bit, `on_pixels` rundete mit 64. Genau auf einem halben Pixel sprang eine Hervorhebung um ein Pixel, wenn ihre Seite zwischen Elementen und Streifen wechselte. Das ist behoben. Danach: 0 falsche von 7.792 Bildern.

## Geprüft

- Tests: Stellen neben und zwischen Zeilen, in Spalten, gedrehter, senkrechter und schräger Text, Wörter und Zeilen, rückwärts, mehrere Seiten, Erweitern, Ziehen vor dem Text, Trennstriche, Abbrechen, ein Fehler der Zwischenablage
- Im Fenster, über Fensternachrichten: Ziehen, Doppel- und Dreifachklick, Weiterziehen, Umschalt+Klick, Scrollen am Rand, Tasten in und außerhalb von Textfeldern, Umlaute, Seiten mit `/Rotate` und `/CropBox`, schwarze Seiten, Kontextmenü, belegte Zwischenablage, anderes Dokument mitten im Kopieren, helles und dunkles Aussehen
- Mit der echten Maus: Zeiger über Text, Rand, Lücke, Leiste und Scrollbalken

## Wo die Reihenfolge falsch wirkt

Von den Zeilen des Korpus springen in fast allen Dateien unter 3 % nach oben, ohne dass eine neue Spalte beginnt. Auffällig sind:

- **Haushaltsanhang, Tabellen** (etwa Seite 727): Die Zahlen einer Zeile stehen vor ihrer Beschriftung, die Zeilennummer danach.
- **`pdfjs-tracemonkey`, Seite 13:** Diagramme zuerst Beschriftung für Beschriftung, der Text der Seite danach. Ihre Schrift ist außerdem falsch benannt, heraus kommen Zeichen wie `)*+,-./`. Das erkennt der Hinweis nicht, weil es gültige Zeichen sind.
- **`pdfjs-perf_structure_forms`:** 800 kleine Formulare, ein Viertel der Zeilen springt zurück.
- **`irs-i1040gi-2023`, Seite 1:** Vermerke der Druckerei stehen im Text, sind auf der Seite aber nicht zu sehen. „Alles auswählen“ kopiert sie mit.

## Kopierverbot

Eine verschlüsselte PDF kann das Kopieren und das Drucken verbieten. Blatt beachtet beides, so entschieden am 29. Dezember 2026. Was beim Drucken gilt, steht in [drucken.md](drucken.md#bedienung).

- **Gesperrt** ist jeder Weg, auf dem Text der Seiten kopiert wird: Strg+C, Kontextmenü und Menü, für eine Stelle wie für das ganze Dokument. Die Zwischenablage behält, was sie hat, und unten steht „The author of this document does not allow copying its text“.
- **Erlaubt bleiben** Lesen, Suchen, die Trefferliste und das Auswählen.
- **Die Adresse eines Links** lässt sich weiter kopieren („Copy link address“). Sie ist kein Text der Seite, sondern das Ziel des Links, und Blatt zeigt sie ohnehin an.
- **Ausnahme:** Wer die Datei mit dem Passwort des Eigentümers geöffnet hat, darf alles. Mit dem Benutzerpasswort gelten die Verbote. Wie Blatt die beiden unterscheidet, steht in [passwort.md](passwort.md#benutzer-und-eigentümer).

Die Verbote sind einzelne Bits der Zahl `/P`. Manche Programme schreiben sie mit Vorzeichen, manche ohne; Blatt liest beides.

| Bit | Wert | erlaubt | fehlt es in der Datei |
| --- | --- | --- | --- |
| 3 | 4 | Drucken | druckt Blatt nicht |
| 4, 11 | 8, 1024 | Seiten ändern, eines von beiden genügt | ändert Blatt keine Seiten |
| 5 | 16 | Kopieren | kopiert Blatt nicht |
| 6 | 32 | Anmerkungen ändern | markiert Blatt nicht und setzt keine Notizen |
| 10 | 512 | Text für Vorlesehilfen | ändert sich nichts |
| 12 | 2048 | Drucken in voller Qualität | ändert sich nichts, weil Blatt nur Bilder druckt |

**Woher Blatt das weiß.** hayro braucht `/P` nur zum Entschlüsseln und gibt es nicht heraus. `TextDocument::permissions` liest deshalb den Trailer noch einmal, und zwar den, auf den das Ende der Datei zeigt, als Tabelle oder als Stream. Den nimmt auch hayro. Trailer älterer Fassungen zählen nicht, ebenso wenig Bytes, die nur wie eine Verschlüsselung aussehen, etwa in einer eingebetteten PDF. Nur wenn das Ende der Datei beschädigt ist, sucht Blatt rückwärts nach dem letzten `/Encrypt`, das zu einer Verschlüsselung führt.

**Wann.** Erst beim Kopieren oder Drucken, auf deren Threads. Beim Start und beim Scrollen passiert davon nichts. Gemessen auf einem Core i9-12900KF, Release-Build:

| | Zeit |
| --- | --- |
| Unbeschädigte Dateien des Korpus | höchstens 0,02 ms |
| Größte Datei, `commons-napanee-express-1890`, 19 MB | 0,001 ms |
| Dieselbe Datei mit beschädigtem Ende, also ganz durchsucht | 11,5 ms |

Im Korpus verbieten vier Dateien etwas, jeweils Drucken und Kopieren zugleich: `qpdf-aes-256-owner`, `qpdf-rc4-128-owner`, `qpdf-rc4-40-owner` und `qpdf-rc4-128-user-password`; die letzte braucht ein Passwort. Von den übrigen vier verschlüsselten erlauben drei alles, und `pdfjs-encrypted-attachment` öffnet hayro nicht. Nachsehen und nachmessen:

```powershell
cargo run --release -p blatt-text --example permissions -- datei.pdf
```

**Geprüft:**

- Tests: `/P` mit und ohne Vorzeichen, jedes Verbot einzeln, Wörterbuch im Trailer und als eigenes Objekt, Xref-Stream, mehrere Trailer, `/EncryptMetadata`, Zufallstreffer, beschädigte und unverschlüsselte Dateien; dass die Zwischenablage unberührt bleibt, auch wenn Blatt den Text schon gelesen hat; dass kein Druckdialog aufgeht; dass die Suche geht.
- Im Fenster, über Fensternachrichten: zwei gesperrte Dateien des Korpus, je eine Datei mit nur einem der Verbote und eine freie, mit Tasten, Menü und Kontextmenü, dazu die Suche und die Adresse eines Links.

**Grenze:** Steckt in einer beschädigten Datei unkomprimiert eine fremde PDF, die etwas verbietet, kann Blatt deren Verbot für das der Datei halten. In unbeschädigten Dateien geht das nicht.

Andere Programme:

- Beachten es: Acrobat und Chrome (nach allgemeiner Kenntnis, nicht nachgeprüft), [SumatraPDF](https://forum.sumatrapdfreader.org/t/bypass-pdf-copy-protection-document-restrictions/583) (kopiert dann nur ein Bild), [Okular](https://userbase.kde.org/Okular) (abschaltbar).
- Beachten es nicht: [Firefox](https://bugzilla.mozilla.org/show_bug.cgi?id=1663843) (einschaltbar), [Evince](https://bugzilla.gnome.org/show_bug.cgi?id=382700).

Das Verbot ist nur eine Bitte an das Programm: Die Datei ist auch ohne Passwort des Eigentümers vollständig lesbar.

## Bekannte Lücken

- Auswählen mit der Tastatur (Umschalt+Pfeil) gibt es nicht, ebenso wenig Spalten mit Alt oder Bilder.
- Ein über zwei Zeilen getrenntes Wort wählt der Doppelklick nur bis zum Zeilenende aus. Bei Chinesisch und Japanisch gilt ein Wechsel der Schriftart als Wortgrenze.
- Die Flächen nutzen feste Ober- und Unterlängen, siehe [spike-text.md](spike-text.md). Umlaute auf Großbuchstaben ragen heraus, und bei nicht eingebetteten Schriften kann der Rand um wenige Prozent abweichen.
- Doppelt gedruckter Text (unechter Fettdruck) wird doppelt kopiert.
- Klicktempo und Klickabstand sind fest (500 ms, 4 Pixel), die Einstellung von Windows wird nicht gelesen.
- Nicht geprüft: Linux und macOS, Touchscreen, ein echter Screenreader, mehrere Bildschirme mit verschiedener Skalierung.

## Nachmessen

```powershell
cargo run --release -p blatt-app --features bench -- --bench-select datei.pdf
```

```powershell
cargo run --release -p blatt-text --example select-bench -- datei.pdf
```

`--bench-select` kopiert, ohne die Zwischenablage zu verändern.
