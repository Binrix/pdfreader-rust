# Text markieren, unterstreichen, durchstreichen

Stand: 1. Januar 2027 · Schritt 24 aus dem [Fahrplan](fahrplan.md), geplant in [bearbeiten.md](bearbeiten.md)

Blatt markiert Text mit Textmarker, Unterstrich und Durchstrich in vier Farben. Markierungen lassen sich anklicken, umfärben und löschen, auch die aus anderen Programmen.

Kurzfassung: Eine Markierung steht im nächsten Bild, nach 2 bis 6 ms. Aus der neuen Datei gezeichnet ist sie in Textdokumenten nach 16 bis 29 ms, gefordert waren 50 ms, bei der gescannten Zeitschrift nach 141 ms. Alle 94 Testdateien, die sich ändern lassen, kommen durch Markieren, Speichern, Umfärben und Löschen, und neben der Markierung ändert sich nichts Sichtbares. Der PDF-Leser von Windows zeigt die Markierungen an denselben Stellen. Von einer gelöschten Markierung bleibt nichts in der Datei, auch kein Kommentar. Start, Bildrate, Textauswahl, Drehen und Löschen sind so schnell wie vorher.

## Bedienung

Alles gilt, solange „Bearbeiten“ an ist (E).

| Aktion | Eingabe |
| --- | --- |
| Ausgewählten Text markieren | H Textmarker, U unterstreichen, S durchstreichen; Knöpfe in der Leiste; Rechtsklick auf die Auswahl |
| Mit dem Werkzeug markieren | ohne Auswahl H, U oder S, dann über den Text ziehen; Doppelklick markiert ein Wort, Dreifachklick die Zeile |
| Werkzeug weglegen | dieselbe Taste noch einmal, oder Esc |
| Farbe wählen | 1 gelb, 2 grün, 3 blau, 4 rot, oder die Farbpunkte in der Leiste |
| Markierung auswählen | anklicken; mit der Tastatur M und Umschalt+M zur nächsten und vorigen |
| Umfärben | auswählen, dann Farbe wählen |
| Löschen | auswählen, dann Entf oder Papierkorb; Rechtsklick „Delete marking“ |
| Auswahl aufheben | Klick daneben, Esc |

- **Farben:** Jedes Werkzeug merkt sich seine letzte Farbe, auch bis zum nächsten Start (`highlight-color`, `underline-color` und `strikeout-color` in `settings.txt`). Linien haben kräftigere Töne als der Textmarker, sonst sähe man sie auf Weiß kaum.
- **Die Leiste** zeigt statt der Werkzeuge für Seiten die Farben, solange ein Werkzeug zum Markieren in der Hand oder eine Markierung ausgewählt ist. Daneben steht, was gerade gilt, zum Beispiel „Highlight with a comment selected“.
- **Nach H mit ausgewähltem Text** ist die neue Markierung gleich ausgewählt. Passt die Farbe nicht, genügt ein Klick auf eine andere.
- **Über mehrere Seiten** ist eine Markierung ein einziger Schritt für Rückgängig. In der Datei bekommt jede Seite ihre eigene, so verlangt es der Standard. Strg+A und H markieren das ganze Dokument; dauert das länger, steht es unten, und Esc bricht ab.
- **Links** unter einer Markierung funktionieren weiter. Ein Klick folgt dem Link; die Markierung dort wählt man mit Rechtsklick „Select marking“ aus oder mit einem Klick neben dem Link. Mit einem Werkzeug in der Hand folgt Blatt keinen Links.
- **Text auswählen** geht auf einer Markierung wie überall: ziehen oder doppelt klicken.
- **Entf** löscht zuerst die ausgewählte Markierung. Gleich danach oder mit einem Werkzeug in der Hand löscht es keine Seite, auch wenn man zweimal drückt.
- **Gesperrte Markierungen,** die ihr Programm als nicht änderbar gekennzeichnet hat, lässt Blatt in Ruhe und sagt das.
- **Scans** lassen sich markieren, wenn sie unsichtbaren Text aus einer Texterkennung haben. Ohne Text sagt Blatt, dass es nichts zu markieren gibt.

### Kommentare

Hat eine Markierung aus einem anderen Programm einen Kommentar, fragt Blatt vor dem Löschen: „Delete this marking with its comment?“ Die Frage zitiert den Kommentar und die Antworten darauf. Strg+Z holt alles zurück, solange die Datei offen ist, auch nach dem Speichern.

Beim Umfärben bleibt der Kommentar.

### Verbote

Der PDF-Standard hat für Anmerkungen ein eigenes Recht (Bit 6). Das Recht für Seiten (Bit 4 oder 11) schließt es nicht ein.

| Das Dokument verbietet | Was geht |
| --- | --- |
| Seiten ändern | nur markieren |
| Anmerkungen | nur Seiten drehen, löschen und verschieben |
| beides | „Bearbeiten“ bleibt aus: „The author of this document does not allow changing it“ |

Was nicht erlaubt ist, steht blass in der Leiste; wer die Taste drückt, erfährt den Grund. Mit dem Eigentümerpasswort geht alles.

## So funktioniert es

```
ausgewählter Text ─→ Zeilen mit vier Ecken ─→ Command in blatt-doc ─┬─→ Vorschau auf den alten Kacheln
                                                                    └─→ blatt-pdf ─→ Bytes ─→ hayro ─→ neue Kacheln
```

### Wo markiert wird

Die Stellen kommen aus dem Text, den Blatt zum Auswählen ohnehin gelesen hat. Jede Zeile wird ein Viereck mit vier Ecken in Leserichtung. Deshalb liegt der Strich auch bei schrägem, senkrechtem oder gedrehtem Text unter den Buchstaben. Gespeichert werden sie in den Koordinaten der geöffneten Datei. Drehen, Verschieben und Löschen von Seiten ändert daran nichts: Die Markierung gehört zur Seite und geht mit ihr.

Seiten, die noch niemand angesehen hat, liest ein eigener Thread. Das kommt nur vor, wenn die Auswahl weit über die Ansicht hinausgeht.

### Vorschau

Bis die neue Datei gezeichnet ist, vergehen bei Scans über 130 ms. So lange zu warten, fühlt sich träge an. Ein halbdurchsichtiges Rechteck darüber hilft nicht: Kräftiges Gelb würde den Text verdecken, und beim Wechsel zum echten Bild sähe man einen Sprung.

Blatt malt die Markierung deshalb direkt in die Kacheln, die es schon hat, und rechnet dabei wie hayro: Der Textmarker multipliziert, Linien decken. Kommen die neuen Kacheln, sehen sie genauso aus. In den Tests weichen Flächen und Linien um höchstens 2 von 255 Stufen ab, nur an den Rändern schräger Flächen sind es einzelne Pixel mehr.

Auch eine andere Farbe und das Löschen eines Textmarkers von Blatt sind sofort zu sehen, weil sich das Multiplizieren umkehren lässt. Zwei Dinge lassen sich nicht vormalen und ändern sich erst mit dem neuen Bild: was unter einer gelöschten Linie lag, und wie ein anderes Programm seine Markierung gezeichnet hat.

### Löschen

- **Neue Markierungen** dieser Sitzung fallen einfach weg, denn Blatt rechnet immer von der geöffneten Datei aus.
- **Stand sie schon in der Datei,** wird beim Speichern neu geschrieben. Mit ihr gehen Kommentar, Fenster, Antworten, ihr Erscheinungsbild und ihr Element in der Struktur für Screenreader. Behandelt das andere Programm mehrere Anmerkungen als eine, zum Beispiel Durchstrich und Ersatztext, gehen alle davon.
- **Umfärben** löscht nichts und wird angehängt.

### Privates

In eine neue Markierung schreibt Blatt nur Art, Ort, Farbe und Erscheinungsbild, keinen Namen und kein Datum. Den Verfasser einer vorhandenen Markierung lässt es beim Umfärben stehen.

## Aufbau

| Ort | Aufgabe |
| --- | --- |
| `blatt-text` | `SelectableText::quads`: die Ecken der ausgewählten Zeilen. `Permissions::annotate` |
| `blatt-pdf` | `Markup` in vier Arten, die vierte (Wellenlinie) nur für Markierungen anderer Programme; `existing` liest vorhandene und findet, was zu ihnen gehört |
| `blatt-doc` | `State` aus Seiten und Anmerkungen; `AddAnnotations`, `RecolorAnnotations`, `DeleteAnnotations`. Hängt jetzt von `blatt-pdf` ab, weil dort steht, was eine Anmerkung ist |
| `blatt-view` | `Viewer::paint` malt auf die Kacheln, die für neue einspringen |
| `blatt-crypt` | `decode_text` ist hierher umgezogen, weil ihn jetzt zwei Crates brauchen |

| Modul in `blatt-app` | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `marks` | welche Markierungen auf einer Seite zu sehen sind, welche an einer Stelle liegt, die Farben | nein |
| `touch` | die Vorschau | nein |
| `marking` | liest die Zeilen langer Auswahlen auf einem eigenen Thread | nein |
| `app/mark` | Werkzeug, Auswahl, Umfärben, Löschen, Springen von einer zur nächsten | ja |
| `ui/edit-bar.slint` | Werkzeuge und Farben | – |

Neue Pakete gibt es nicht.

**Für Notizen und Freihand** (Schritte 25 und 26):

- **Neue Art:** eine Variante von `blatt_pdf::Annotation` mit Erscheinungsbild in `annotation.rs`. Einfügen, Löschen, Rückgängig, Speichern und das Mitgehen mit Seiten kommen dann von selbst.
- **Vorhandene:** `existing.rs` liefert bisher nur Markierungen von Text. Was dazukommt, lässt sich danach ebenso löschen. Für geänderten Text einer Notiz braucht `Revised` eine weitere Variante, und `needs_rewrite` muss sie wie das Löschen behandeln, weil alter Text nicht in der Datei bleiben darf.
- **Auswahl:** `Marking::chosen` merkt sich Nummern und weiß nichts von der Art. `marks::Mark` ist auf Markierungen von Text zugeschnitten und braucht für andere Arten eine eigene Fläche zum Anklicken.
- **Vorschau:** `touch` malt Vierecke. Freihandlinien lassen sich daraus zusammensetzen, wie jetzt schon die Wellenlinie.

### Werkzeuge und die Plugin-Schnittstelle

Im [Konzept](konzept.html) steht, dass die Werkzeuge intern über dieselbe Schnittstelle laufen sollen wie Erweiterungen. Das tun sie noch nicht: `blatt-api` kennt nur Befehle und Ereignisse, und die App benutzt sie bisher gar nicht. Die Werkzeuge sind gewöhnlicher Code der App.

Vorbereitet ist es so weit, dass kein Werkzeug an der Datei vorbei schreibt: Jede Änderung ist ein `Command`, und `AddAnnotations` nimmt fertige Beschreibungen ohne Bezug zur Oberfläche. Für eine Erweiterung fehlten später:

1. im `Manifest` ein Eintrag für Werkzeuge, mit Name, Symbol und Taste,
2. ein Ereignis „über diesen Text gezogen“ mit Seite und Zeilen, und eine Funktion im `Host`, die Anmerkungen entgegennimmt,
3. ein Recht dafür; `DocumentAccess::Write` deckt es ab, das Verbot des Dokuments müsste der Kern prüfen,
4. die Entscheidung, wer die Vorschau malt. Ohne eine Beschreibung in Flächen und Farben kann der Kern das nicht für fremde Werkzeuge tun.

## Messwerte

Rechner und Verfahren wie in [drehen-speichern.md](drehen-speichern.md#messwerte), Release-Build mit LTO.

### Markieren

Zeit vom Befehl in der App bis zum fertigen Bild, Median (längste), 9 Markierungen je Datei, beim Umfärben 5, bei 113 %:

| Datei | Werkzeug | im nächsten Bild | neue Bytes sind da | neu gezeichnet |
| --- | --- | ---: | ---: | ---: |
| 14 Seiten Text | Textmarker | 5,7 ms (7,2) | 3,8 ms | 16,2 ms (18,5) |
| | Unterstreichen | 2,7 ms (3,3) | 2,8 ms | 16,3 ms (17,0) |
| `irs-p17-2023`, 142 Seiten | Textmarker | 5,6 ms (6,3) | 5,4 ms | 18,2 ms (19,7) |
| | Unterstreichen | 2,8 ms (4,6) | 6,7 ms | 20,2 ms (23,5) |
| Haushaltsanhang, 1.298 Seiten, 15 MB | Textmarker | 3,9 ms (4,7) | 13,4 ms | 24,8 ms (25,9) |
| | Unterstreichen | 3,7 ms (4,2) | 16,1 ms | 29,2 ms (30,3) |
| Zeitschrift, gescannt, 18 MB | Textmarker | 1,8 ms (2,6) | 5,1 ms | 141 ms (144) |
| | Unterstreichen | 1,6 ms (2,6) | 5,9 ms | 142 ms (146) |

- **Umfärben, Löschen und Rückgängig** dauern so lang wie Markieren, im längsten Fall 31 ms in Textdokumenten. Weiße Flächen gab es dabei in keinem Bild.
- **Löschen** einer Linie und fremder Markierungen sieht man erst in der letzten Spalte, alles andere in der ersten.
- **Das ganze Dokument** mit Strg+A und H: Bei 14 Seiten Text ist die neue Datei nach 20 ms da, bei 142 Seiten nach 61 ms, bei 1.298 Seiten nach 1,0 s. Das Fenster bleibt dabei bedienbar; zwei Bilder kamen zu spät, das längste nach 23 ms. Durch die markierten Seiten scrollt Blatt mit über 230 Bildern/s. Bei 1.298 markierten Seiten braucht jede weitere Änderung rund 0,7 s, bis sie neu gezeichnet ist, weil der Anhang immer ganz neu entsteht.
- **Speichern** dauert mit Markierungen so lang wie ohne: 9 ms bei 3 MB, 18 ms bei 18 MB. Mit 1.298 markierten Seiten sind es 67 ms.

### Vorher und nachher

„Vorher“ ist `main` (7d70b5f), beide Programme liefen abwechselnd.

Start: `--startup`, je 40 Läufe (`irs-p17-2023`: 90), abwechselnd zuerst die eine und die andere Fassung, Median (Spanne).

| | 14 Seiten Text vorher | nachher | `irs-p17-2023` vorher | nachher |
| --- | --- | --- | --- | --- |
| Erstes Bild, bereits scharf | 156 ms (153–162) | 156 ms (153–166) | 156 ms (149–167) | 157 ms (148–164) |
| Fenster sichtbar | 169 ms (162–176) | 169 ms (163–179) | 169 ms (161–178) | 169 ms (158–177) |
| Privater Speicher | 115 MB | 115 MB | 123 MB | 123 MB |

Im Mittel der Paare unterscheiden sich die Fassungen um 0,3 ± 0,5 und 0,2 ± 0,4 ms, also nicht messbar.

Bildrate und Textauswahl mit `irs-p17-2023`: `--bench` und `--bench-select`, Median aus 3 Läufen. „Arbeit“ ist die mittlere Rechenzeit des UI-Threads je Bild.

| | Bilder/s vorher | nachher | Arbeit vorher | nachher |
| --- | ---: | ---: | ---: | ---: |
| Scrollen, 1,5 px/pt | 234 | 235 | 0,20 ms | 0,18 ms |
| Zoomstufen | 229 | 231 | 0,22 ms | 0,18 ms |
| Scrollen, 2,93 px/pt | 233 | 233 | 0,22 ms | 0,19 ms |
| Schnelles Scrollen | 241 | 239 | 0,21 ms | 0,20 ms |
| Schnelle Zoomfolge | 231 | 232 | 0,21 ms | 0,19 ms |
| Text auswählen bei 113 % | 230 | 230 | 0,28 ms | 0,25 ms |
| Text auswählen bei 25 % | 230 | 229 | 0,25 ms | 0,24 ms |
| Scrollen, alles ausgewählt | 236 | 235 | 0,20 ms | 0,20 ms |

Bearbeiten mit `irs-p17-2023`: `--bench-edit`, Median (längste) aus 8 Läufen.

| | vorher | nachher |
| --- | ---: | ---: |
| Seite drehen, im nächsten Bild | 2,6 ms | 2,5 ms |
| Seite drehen, neu gezeichnet | 13,2 ms (17,6) | 13,2 ms (17,5) |
| Seite löschen | 1,9 ms (7,7) | 2,3 ms (9,7) |
| Seite verschieben | 0,9 ms (1,8) | 0,9 ms (1,9) |
| Alle Seiten drehen, neu gezeichnet | 16,5 ms (21,5) | 16,9 ms (24,3) |
| „Bearbeiten“ einschalten, bis alles scharf ist | 45 ms (56) | 51 ms (56) |

- **Einschalten** dauert etwas länger, weil die Leiste mehr Knöpfe hat. Sie entstehen erst dann und kosten beim Start nichts.
- **Solange die Leiste zu sehen ist,** kostet jedes Bild rund 0,03 ms mehr. Zeit ist für eines 3,6 ms, und die Bildrate bleibt gleich.
- **Das Programm** ist 26,1 statt 25,6 MB groß.

## Geprüft

- **Testkorpus:** Das Werkzeug `marks` markiert in jeder Datei vier Zeilen Text auf alle Arten, speichert, öffnet das Ergebnis neu, färbt um, speichert und öffnet wieder, und löscht. Nach jedem Schritt vergleicht es die Seite Pixel für Pixel. 94 von 94 Dateien stimmen, in 24 davon gibt es keinen Text, dort steht die Markierung an einer festen Stelle. Nach dem Löschen sieht jede Seite genau aus wie vorher, und das Erscheinungsbild der Markierung ist auch in entpackten Datenblöcken nicht mehr zu finden. Sechs Dateien lassen sich nicht ändern, wie schon vorher.
- **Neben der Markierung** ist in keiner Datei ein sichtbarer Unterschied. Ganz ohne Unterschied geht es beim Textmarker aber nicht: In 25 Dateien rundet hayro die übrige Seite anders, sobald etwas durchscheint, um höchstens 5 von 255 Stufen. Das war schon in [Schritt 21](pdf-schreiben.md#geprüft) so. Bei Unterstrich und Durchstrich betrifft es eine Datei.
- **Mit dem PDF-Leser von Windows:** Er öffnet 90 der 94 Originale. In 86 stimmt jedes geprüfte Pixel, für alle Arten, vor und nach dem Umfärben und nach dem Löschen. Drei zeichnet er schon unverändert nicht jedes Mal gleich. In einer weichen beim Unterstreichen zwei Pixel in einem Farbverlauf ab.
- **Auf besonderen Seiten:** Tests zeichnen alle Arten auf Seiten mit `/Rotate` 0, 90, 180 und 270 und verschobenem Ausschnitt, mit waagerechtem, schrägem und aufwärts laufendem Text, und prüfen jedes Pixel. Im Fenster und mit Windows ist dasselbe an einer eigenen Datei geprüft.
- **Markierungen anderer Programme:** Im Testkorpus gibt es keine. Geprüft ist an selbst gemachten Dateien, die nachbilden, wie Acrobat Kommentare, Fenster, Antworten und Ersatztext verbindet: lesen, umfärben, löschen, auch direkt in der Seite stehende, versteckte, gesperrte und auf zwei Seiten verwendete.
- **Nichts bleibt zurück:** Zwölf Wörter, jedes an einer anderen Stelle (Verfasser, Kommentar, formatierter Kommentar, Antwort auf die Antwort, Ersatztext für Screenreader …), sind nach dem Löschen nirgends in der Datei, auch zusammen mit Drehen, Verschieben und Löschen von Seiten.
- **Geschützte Dateien:** Zwei neue Testdateien mit Kommentar, geschrieben mit .NET und dem RC4 von Windows. Ohne Passwort ist nach dem Umfärben und Löschen nichts Neues lesbar, mit Passwort stimmt der Inhalt. Zwei weitere verbieten nur Anmerkungen oder jede Änderung.
- **Verfälschte Dateien:** 4.000 Fassungen einer Datei mit Markierungen, in denen Blatt liest, umfärbt und löscht. Nichts stürzt ab oder hängt.
- **Jedes Bild:** Der Pixeltest markiert jetzt auch, mit und ohne Werkzeug, färbt um, löscht, dreht und macht rückgängig, während er scrollt und zoomt. In den drei Durchläufen waren 0 von 60.265 Bildern falsch. Die Rahmen um ausgewählte Markierungen sind ausgenommen, ihre runden Ecken lassen sich schlecht vorhersagen.
- **Im Fenster, über Fensternachrichten und mit Kopien:** alle neuen Tasten, Knöpfe, Farben und Einträge im Kontextmenü; Doppel- und Dreifachklick; Link unter einer Markierung; die Frage vor dem Löschen mit Abbruch; gesperrte Markierung; Entf zweimal; gedrehte Seite, schräger und senkrechter Text, gescannte Zeitschrift; speichern, neu öffnen, löschen, speichern (kein Wort des Kommentars ist mehr in der Datei), rückgängig machen und wieder speichern (danach ist sie Byte für Byte die alte); geschützte Datei mit Passwort; alle drei Verbote; Fenster mit 750 Pixeln Breite.
- **Drucken:** Ein Test druckt ein markiertes, nicht gespeichertes Dokument auf einen gedachten Drucker und findet das Gelb auf der richtigen Seite.

Selbst prüfen:

```powershell
cargo run --release -p blatt-pdf --example corpus -- marks --out C:\temp\marked corpus
```

```powershell
powershell -ExecutionPolicy Bypass -File tools\check-with-windows.ps1 -Changed C:\temp\marked -Corpus corpus -Marks
```

```powershell
cargo run --release -p blatt-app --features bench -- --bench-mark datei.pdf
```

Das letzte schreibt Kopien in den Ordner für temporäre Dateien (`blatt-bench-….pdf`). Die geöffnete Datei bleibt, wie sie ist.

## Bekannte Lücken

**Nicht geprüft**

- **Dateien aus Acrobat, Vorschau oder anderen Programmen.** Nachgebildet sind sie nach dem Standard; was echte Programme daraus machen, kann abweichen. Auch wie Acrobat, Edge und Firefox die Markierungen von Blatt zeigen, kommt erst in Schritt 31 dran.
- **Linux und macOS:** nicht übersetzt und nicht ausprobiert. Eigenen Code je System gibt es in diesem Schritt nicht.
- **Ein echter Screenreader,** Touch und Stift, das helle Aussehen der neuen Teile und Bildschirme mit anderer Skalierung.
- **Drucken durch den Dialog** mit Markierungen.

**Fehlt**

- **Markierungen ohne eigenes Bild** aus anderen Programmen zeigt hayro nicht, und deshalb lassen sie sich auch nicht anklicken. Das gehört zu Schritt 25, der dasselbe Problem bei Notizen löst.
- **Kommentare lesen** kann man nur in der Frage vor dem Löschen. Auch das kommt mit Schritt 25.
- **Mit der Tastatur allein** lässt sich nur das ganze Dokument markieren, weil sich Text in Blatt nicht mit der Tastatur auswählen lässt, siehe [textauswahl.md](textauswahl.md#bekannte-lücken).
- **Zweimal markierter Text** wird dunkler, statt die Farbe zu wechseln. Zum Umfärben klickt man die Markierung an.
- **Private Daten anderer Programme:** Legt ein Programm seine Kommentare außer in der Anmerkung noch unter einem eigenen Namen ab, den kein Standard kennt, bleibt diese Kopie stehen.
- **Spalten und Tabellen:** Markiert wird, was die [Textauswahl](textauswahl.md#wo-die-reihenfolge-falsch-wirkt) liefert, also in der Reihenfolge der Datei.
