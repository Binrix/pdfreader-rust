# Notizen und Kommentare

Stand: 1. Januar 2027 · Schritt 25 aus dem [Fahrplan](fahrplan.md), geplant in [bearbeiten.md](bearbeiten.md)

Blatt klebt Notizen auf eine Seite und zeigt, was in Notizen und Kommentaren steht, auch in denen aus anderen Programmen. Ändern, verschieben, umfärben und löschen geht bei allen.

Kurzfassung: Eine neue Notiz steht im nächsten Bild, nach rund 3 ms. Aus der neuen Datei gezeichnet ist sie in Textdokumenten nach 12 bis 22 ms, bei der gescannten Zeitschrift nach 139 ms. Alle 94 Testdateien, die sich ändern lassen, kommen durch Setzen, Speichern, Ändern, Verschieben und Löschen, und neben der Notiz ändert sich kein Pixel. Der PDF-Leser von Windows zeigt die Notizen an denselben Stellen. Von einem geänderten oder gelöschten Text bleibt nichts in der Datei, auch nicht im Fenster der Notiz oder in der Struktur für Screenreader. Blatt schreibt weder Namen noch Datum hinein. Start, Bildrate, Textauswahl und die übrigen Werkzeuge sind so schnell wie vorher.

## Bedienung

### Lesen

Dafür muss „Bearbeiten“ nicht an sein. Es geht auch in Dokumenten, die jede Änderung verbieten.

| Aktion | Eingabe |
| --- | --- |
| Notiz oder Kommentar lesen | anklicken; über allem, was etwas zu lesen hat, wird der Mauszeiger zur Hand |
| Zur nächsten, zur vorigen | M, Umschalt+M |
| Schließen | Esc, Kreuz auf der Karte, Klick daneben |

Neben der Notiz erscheint eine Karte mit dem Text, den Antworten und den Verfassern, soweit sie in der Datei stehen. Lange Texte scrollt man mit dem Mausrad oder, wenn die Karte die Tastatur hat (Tab), mit den Pfeiltasten.

- **Kommentare an Markierungen** liest man genauso. Ohne „Bearbeiten“ springt M nur zu dem, was etwas zu lesen hat.
- **Status** wie „Accepted“, den Acrobat vergibt, steht als Antwort auf der Karte.
- **Sehr lange Texte** zeigt Blatt bis 10.000 Zeichen und dann „…“. Solche Texte lassen sich nicht ändern, sonst ginge der Rest verloren.
- **Steuerzeichen** lässt Blatt weg, auch die unsichtbaren, mit denen sich „fdp.exe“ als „exe.pdf“ tarnen kann.

### Schreiben und ändern

Alles hier gilt, solange „Bearbeiten“ an ist (E).

| Aktion | Eingabe |
| --- | --- |
| Notiz setzen | N oder Knopf in der Leiste, dann auf die Seite klicken; Rechtsklick „Add note“ |
| Notiz setzen ohne Maus | N, dann Enter: Sie landet in der Mitte der Ansicht |
| Fertig geschrieben | Esc, Strg+Enter, Haken auf der Karte oder Klick daneben |
| Text ändern | Doppelklick auf die Notiz; auswählen und Enter; Klick in den Text der Karte |
| Kommentar an eine Markierung schreiben | Markierung auswählen, dann Enter oder die Sprechblase in der Leiste; Rechtsklick „Write comment“ |
| Verschieben | ziehen; mit der Tastatur auswählen und die Pfeiltasten |
| Umfärben | auswählen, dann 1 bis 4 oder die Farbpunkte |
| Löschen | auswählen, dann Entf oder Papierkorb; Rechtsklick „Delete note“ |

- **Esc verwirft nichts.** Der Text bleibt, und Strg+Z nimmt ihn zurück. Ein ganzer Text ist ein Schritt, nicht jeder Buchstabe; solange man schreibt, wirkt Strg+Z im Feld.
- **Buchstaben sind beim Schreiben nur Buchstaben.** Strg+S speichert mitten im Schreiben, mit dem Text bis dahin.
- **Eine leere Notiz** bleibt nicht zurück. Wer den Text einer vorhandenen Notiz löscht, löscht sie.
- **Eine Notiz je Griff:** Nach dem Setzen ist das Werkzeug weggelegt. Sonst klebte der Klick, mit dem man das Schreiben beendet, gleich die nächste.
- **Mehrere Schritte mit den Pfeiltasten** sind ein einziger Schritt für Rückgängig. Eine Notiz bleibt dabei auf ihrer Seite.
- **Farben** sind die des Textmarkers. Blatt merkt sich die letzte (`note-color` in `settings.txt`).
- **Hängen Antworten anderer daran,** fragt Blatt vor dem Löschen und zitiert sie, wie schon bei [Markierungen](text-markieren.md#kommentare). Das gilt auch, wenn jemand den Text leert und gleich speichert, druckt, das Fenster schließt oder ein anderes Dokument öffnet: Erst kommt diese Frage, nach „Delete“ geht es weiter, nach „Cancel“ bleibt das Dokument offen.

### Verbote und Sperren

Für Notizen und Kommentare gilt das Recht für Anmerkungen, siehe [text-markieren.md](text-markieren.md#verbote). Lesen ist immer erlaubt.

| Die Datei sagt | Was Blatt tut |
| --- | --- |
| Anmerkungen verboten | N und der Knopf sagen: „The author of this document does not allow marking its text or adding notes“. Das Eigentümerpasswort hebt es auf |
| Notiz gesperrt (`Locked`, `ReadOnly`) | weder ändern noch verschieben noch löschen: „This note is locked and cannot be changed“ |
| nur ihr Text gesperrt (`LockedContents`) | verschieben, umfärben und löschen geht, schreiben nicht |

## Wie Notizen aussehen

Ein Zettel mit umgeknickter Ecke und drei Punkten, 20 mal 20 Punkte groß.

- **Auf gedrehten Seiten** zeichnet Blatt ihn aufrecht. Der PDF-Standard will das für Notizen so (`NoRotate`), viele Programme drehen sie trotzdem mit. Deshalb hat das Zeichen nichts, was auf der Seite liegend falsch aussieht. Dreht man eine Seite später, liegt eine Notiz aus der Datei mit ihr auf der Seite; eine in dieser Sitzung gesetzte stellt sich wieder auf.
- **Beim Zoomen** wird er mit der Seite größer und kleiner. Der Standard sähe eine feste Größe vor (`NoZoom`). Blatt zeichnet Notizen aber in das Bild der Seite, wie hayro und der PDF-Leser von Windows auch, und so stehen sie auf Papier und in den Miniaturen an derselben Stelle. Damit man sie bei kleinem Zoom trifft, reagieren sie immer auf einer Fläche von mindestens 24 mal 24 Pixeln.
- **Notizen anderer Programme** behalten ihr Bild, bis man Farbe oder Text ändert. Dann zeichnet Blatt sie neu, weil in dem alten Bild der alte Text stecken kann.

### Anmerkungen ohne eigenes Bild

Nicht jedes Programm legt seinen Anmerkungen ein Bild bei, und hayro zeichnet dann nichts. Blatt zeigt stattdessen seinen Zettel, und Markierungen sehen aus wie die eigenen. In der Datei ändert sich dadurch nichts.

| Art | Was Blatt zeigt |
| --- | --- |
| Notiz | Zettel an der oberen linken Ecke der angegebenen Fläche. Deren Größe zählt nicht, weil viele Programme sie nicht ernst nehmen |
| Textmarker, Unterstrich, Durchstrich, Wellenlinie | wie von Blatt markiert; ein Textmarker ohne Farbe ist gelb |
| Versteckte Anmerkungen (`Hidden`, `NoView`) und Antworten | nichts |
| Linien, Rechtecke, Freihand, Textfelder, Stempel, Dateianhänge | weiter nichts |
| Rahmen um Links | weiter nichts |
| Formularfelder | zeichnet Blatt seit Schritt 27, siehe [formulare.md](formulare.md#felder-ohne-bild) |

Im Testkorpus gibt es keine einzige Notiz. Ohne Bild sind dort 7.179 Links in zwölf Dateien und 227 Formularfelder in fünf.

## So funktioniert es

```
Seite zeichnen:  hayro ─→ was ohne Bild fehlt ─→ Kachel
Schreiben:       Entwurf in der App ─→ fertig ─→ ein Command in blatt-doc ─→ wie bei Markierungen
```

### Fehlende Bilder

Der Renderer zeichnet sie, gleich nach hayro und in dieselbe Kachel. Deshalb stehen sie schon im ersten Bild, auf Miniaturen und auf Papier, und nichts kann flackern. Gesucht wird nur auf der Seite, die gerade entsteht, also unabhängig davon, wie viele das Dokument hat.

Die Formen kommen aus `Annotation::layers` in `blatt-pdf`, derselben Stelle, aus der auch das Bild für die Datei und die Vorschau entstehen. Ein Test vergleicht das Ersatzbild mit dem, das nach einer Änderung in der Datei steht: Sie weichen um höchstens 2 von 255 Stufen ab.

### Was zu lesen ist

Ein Thread liest die Anmerkungen aller Seiten, sobald die erste Seite scharf ist, zusammen mit Gliederung und Seitennamen. Bis dahin ist noch keine anklickbar.

Kommentar, Fenster, Antworten und Status hängen in der Datei nur über Verweise zusammen. `existing.rs` verfolgte sie schon für das Löschen von Markierungen, jetzt liefert es sie auch mit Verfasser. Antworten sind technisch eigene Notizen an derselben Stelle; Blatt zeigt sie nur auf der Karte. Steht im Fenster einer Notiz etwas anderes als in ihr selbst, zeigt die Karte auch das, bis sich der Text ändert.

### Schreiben

Solange jemand schreibt, ist der Entwurf nicht Teil des Dokuments. Das Fenster malt den Zettel selbst. Erst wenn das Schreiben endet, entsteht ein `Command`, und zwar an einer einzigen Stelle (`finish_writing`). Sie wird vor jeder anderen Änderung durchlaufen, ebenso vor dem Speichern, Drucken und Schließen und bevor ein anderes Dokument erscheint. Bleibt danach die Frage nach den Antworten offen, wartet alles Weitere in `app/save` auf sie. So geht kein Text verloren, und keine leere Notiz bleibt übrig.

Danach läuft alles wie bei Markierungen: Die Vorschau malt den Zettel in die alten Kacheln, der Anhang entsteht im Hintergrund, hayro zeichnet neu, siehe [text-markieren.md](text-markieren.md#vorschau).

### In der Datei

- **Art:** `/Text` mit Ort, Farbe, Text und Bild. `/Name /Note` ist für Programme, die ein eigenes Zeichen malen. Die Merkmale sind `Print`, `NoZoom` und `NoRotate`, wie bei Acrobat.
- **Text:** reines ASCII bleibt, wie es ist, alles andere steht in UTF-16. Zeilen enden mit CR, wie der Standard und Acrobat es tun.
- **Kommentare an Markierungen** sind derselbe Eintrag (`/Contents`) an der Markierung.
- **Ohne Angaben zur Person:** kein Name, kein Datum, keine Kennung. Wer Blatt für Kommentare im Team benutzt, sieht seinen Namen also nicht an der Notiz.

### Wenn sich ein Text ändert

Der alte muss aus der Datei verschwinden, und er kann an vielen Stellen stehen. Blatt schreibt die Datei dann neu, wie nach dem Löschen, und lässt weg:

| Stelle | Warum |
| --- | --- |
| `/Contents` und `/RC` | der Text, einfach und mit Formatierung |
| dieselben Einträge im Fenster | manche Programme wiederholen ihn dort |
| ein Fenster, das nicht in der Liste der Seite steht | niemand zeigt es, aber es hätte den alten Text |
| das alte Bild | es kann den Text enthalten |
| Einträge, die der Standard nicht kennt | Programme legen dort eigene Kopien ab |
| Beschreibung in der Struktur für Screenreader | sie kann den Text wiederholen |
| `/M`, Zeitpunkt der letzten Änderung | er stimmt nicht mehr, und einen neuen schreibt Blatt nicht |

**Der Verfasser bleibt** stehen, auch wenn jemand anders den Text ändert. Meist korrigiert man eigene Notizen, und einen anderen Namen dürfte Blatt nur mit Erlaubnis eintragen. Ebenso bleiben die Antworten.

Verschieben und Umfärben löschen nichts und werden angehängt. Beim Verschieben geht das Fenster mit.

## Aufbau

| Ort | Aufgabe |
| --- | --- |
| `blatt-pdf` | `Note`; `Annotation::layers`, das Aussehen in Flächen und Farben; `Revised::Edited` mit Farbe, Text und Ort; `undrawn`, was hayro auslässt; `Existing` mit Verfasser und Antworten |
| `blatt-render-hayro` | `undrawn.rs` zeichnet das Fehlende. Hängt dafür jetzt von `blatt-pdf` ab |
| `blatt-doc` | `EditAnnotations` ändert Farbe, Text und Ort und ersetzt `RecolorAnnotations` |
| `blatt-crypt` | `encode_text` |
| `blatt-testkit` | `discussion`: eine Datei mit Notizen, wie Acrobat sie verbindet |

| Modul in `blatt-app` | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `app/note` | setzen, ziehen, schreiben, die Karte | ja |
| `app/mark` | Auswahl, Farben, Löschen und Springen, für Notizen mit | ja |
| `marks` | was auf einer Seite zu sehen ist und was unter der Maus liegt | nein |
| `ui/note-card.slint` | die Karte | – |

Neue Pakete gibt es nicht.

**Für Freihand** (Schritt 26):

- **Aussehen:** Eine neue Art braucht ihre Flächen in `Annotation::layers`. Datei, Vorschau und das Zeichnen ohne eigenes Bild kommen dann von selbst. Eine Linie lässt sich aus Vierecken zusammensetzen; `touch` rechnet seit diesem Schritt auch mit solchen, die keine Parallelogramme sind.
- **Vorhandene Striche** anderer Programme (`/Ink`) liest `existing.rs`, sobald `annotation` sie kennt. Dann lassen sie sich anklicken, lesen, kommentieren und löschen.
- **Während man zeichnet,** kann der Strich wie der Entwurf einer Notiz im Fenster liegen und erst beim Loslassen ein `Command` werden.
- **Ziehen:** `NoteDrag` verschiebt bisher nur Notizen, `Edit::place` ebenso. Für Striche müsste beides eine Verschiebung statt einer Ecke kennen.
- **Der Radierer** für ganze Striche ist `DeleteAnnotations`.

## Messwerte

Rechner und Verfahren wie in [drehen-speichern.md](drehen-speichern.md#messwerte), Release-Build mit LTO.

### Notizen

Zeit vom Ende des Schreibens oder vom Befehl bis zum fertigen Bild, Median (längste), bei 113 %, aus zwei Läufen mit je 9 neuen Notizen und 5 Änderungen jeder Art:

| Datei | Was | im nächsten Bild | neue Bytes sind da | neu gezeichnet |
| --- | --- | ---: | ---: | ---: |
| 14 Seiten Text | neue Notiz | 3,2 ms (7,4) | 1,1 ms | 12,0 ms (13,7) |
| | anderer Text | 2,6 ms (3,1) | 1,0 ms | 12,1 ms (14,7) |
| | verschieben | 1,0 ms (1,4) | 1,1 ms | 12,3 ms (12,4) |
| `irs-p17-2023`, 142 Seiten | neue Notiz | 3,0 ms (5,3) | 4,1 ms | 15,9 ms (19,6) |
| | anderer Text | 2,3 ms (2,9) | 4,1 ms | 14,3 ms (16,8) |
| | verschieben | 1,1 ms (1,3) | 3,5 ms | 14,2 ms (16,8) |
| Haushaltsanhang, 1.298 Seiten, 15 MB | neue Notiz | 2,9 ms (4,5) | 11,8 ms | 21,6 ms (25,1) |
| | anderer Text | 2,7 ms (3,2) | 19,5 ms | 30,7 ms (42,3) |
| | verschieben | 1,2 ms (1,5) | 12,5 ms | 23,4 ms (38,4) |
| Zeitschrift, gescannt, 18 MB | neue Notiz | 2,7 ms (4,7) | 5,0 ms | 139 ms (144) |
| | anderer Text | 2,6 ms (3,0) | 5,3 ms | 138 ms (141) |
| | verschieben | 0,9 ms (1,0) | 4,6 ms | 136 ms (140) |

- **Umfärben, Löschen und Rückgängig** dauern so lang wie Verschieben, in Textdokumenten höchstens 42 ms. Weiße Flächen gab es in keinem Bild.
- **Speichern** dauert so lang wie ohne Notizen: 9 ms bei 3 MB, 21 ms bei 18 MB.
- **Die erste Karte** nach dem Start kostet ein Bild 8 bis 9 ms, weil sie erst dann entsteht. In einem von zwölf Läufen waren es einmal 104 ms, im allerersten. Der Grund ist nicht geklärt, wiederholen ließ es sich nicht.
- **Nach fehlenden Bildern zu suchen** kostet je Seite höchstens 0,2 ms, im Mittel unter 0,05 ms, und nichts auf Seiten ohne Anmerkungen. Die Anmerkungen aller 1.298 Seiten des Haushaltsanhangs liest Blatt in 0,1 ms, die 142 Seiten von `irs-p17-2023` mit ihren Links in 3 ms.

### Vorher und nachher

„Vorher“ ist `main` (cac7f60), beide Programme liefen abwechselnd.

Start: `--startup`, je 40 Läufe, abwechselnd zuerst die eine und die andere Fassung, Median (Spanne ohne die äußeren 5 %).

| | Vorher | Nachher | Unterschied der Paare |
| --- | --- | --- | ---: |
| 14 Seiten Text, erstes Bild, bereits scharf | 154 ms (150–161) | 155 ms (152–161) | 1,1 ± 0,6 ms |
| `irs-p17-2023` | 157 ms (150–162) | 157 ms (150–163) | 0,3 ± 0,9 ms |
| Haushaltsanhang, 1.298 Seiten | 155 ms (151–162) | 154 ms (151–161) | −0,7 ± 0,7 ms |

Der private Speicher ist gleich: 114, 123 und 129 MB.

Bildrate und Textauswahl mit `irs-p17-2023`: `--bench` und `--bench-select`, Median aus 3 Läufen. „Arbeit“ ist die mittlere Rechenzeit des UI-Threads je Bild.

| | Bilder/s vorher | nachher | Arbeit vorher | nachher |
| --- | ---: | ---: | ---: | ---: |
| Scrollen, 1,5 px/pt | 236 | 234 | 0,20 ms | 0,20 ms |
| Zoomstufen | 230 | 231 | 0,20 ms | 0,20 ms |
| Scrollen, 2,93 px/pt | 235 | 235 | 0,23 ms | 0,21 ms |
| Schnelles Scrollen | 245 | 242 | 0,24 ms | 0,21 ms |
| Schnelle Zoomfolge | 231 | 232 | 0,22 ms | 0,20 ms |
| Text auswählen bei 113 % | 229 | 229 | 0,31 ms | 0,25 ms |
| Text auswählen bei 25 % | 229 | 229 | 0,29 ms | 0,24 ms |
| Scrollen, alles ausgewählt | 234 | 233 | 0,22 ms | 0,18 ms |

Bearbeiten und Markieren mit `irs-p17-2023`: `--bench-edit` und `--bench-mark`, Median (längste) aus 4 und 3 Läufen.

| | vorher | nachher |
| --- | ---: | ---: |
| Seite drehen, im nächsten Bild | 2,5 ms | 2,7 ms |
| Seite drehen, neu gezeichnet | 13,2 ms (16,9) | 13,1 ms (21,7) |
| Seite löschen | 1,9 ms (3,7) | 1,7 ms (4,8) |
| Seite verschieben | 0,8 ms (1,8) | 0,9 ms (1,7) |
| Alle Seiten drehen, neu gezeichnet | 16,4 ms (24,7) | 16,4 ms (35,7) |
| Textmarker, im nächsten Bild | 5,7 ms (6,9) | 5,7 ms (6,7) |
| Textmarker, neu gezeichnet | 17,9 ms (22,1) | 18,6 ms (20,0) |
| Unterstreichen, im nächsten Bild | 2,9 ms (5,3) | 3,0 ms (5,7) |
| Alle 142 Seiten markieren | 65 ms (66) | 64 ms (64) |
| „Bearbeiten“ einschalten, bis alles scharf ist | 47 ms (53) | 51 ms (61) |

- **Einschalten** schwankt von Lauf zu Lauf stärker, als sich die Fassungen unterscheiden. Bei `--bench-mark` waren es 46 und 41 ms.
- **Das Programm** ist 26,8 statt 26,1 MB groß.

## Geprüft

- **Testkorpus:** Das Werkzeug `notes` setzt in jeder Datei eine Notiz, speichert, öffnet das Ergebnis neu, ändert Text und Ort, speichert und öffnet wieder, und löscht. Nach jedem Schritt vergleicht es den Text und die Seite Pixel für Pixel. 94 von 94 Dateien stimmen, und neben der Notiz ändert sich nirgends ein Pixel. Nach dem Ändern und Löschen ist der alte Text auch in entpackten Datenblöcken nicht mehr zu finden. Sechs Dateien lassen sich nicht ändern, wie schon vorher. Eine Gegenprobe, die die Notiz absichtlich an eine falsche Stelle setzt, fällt in allen 94 auf.
- **Mit dem PDF-Leser von Windows:** Er malt für Notizen ein eigenes Zeichen, deshalb vergleicht das Skript den Ort. In 86 Dateien liegt es an der richtigen Stelle, vor und nach dem Verschieben, und nach dem Löschen ist es weg. In zwei schiebt er sein Zeichen selbst beiseite, weil ihre Seiten nur 200 mal 50 Punkte groß sind. Zwei zeichnet er schon unverändert nicht jedes Mal gleich, die übrigen öffnet er auch im Original nicht.
- **Gedrehte Seiten und verschobener Rand:** neun eigene Seiten mit `/Rotate` 0, 90, 180 und 270 und verschobenem Ausschnitt. Blatt zeigt die Notiz auf allen an der richtigen Stelle, Windows auf acht. Die neunte ist 40 mal 30 Punkte groß, dort schiebt er sein Zeichen wieder beiseite.
- **Kommentare wie aus Acrobat:** eine eigene Datei mit Notiz, formatiertem Text, Fenster, Antworten, Antwort auf eine Antwort, Status und Text in der Struktur. Alles lässt sich lesen, ändern und löschen. Jedes Wort steht nur an einer Stelle. Nach dem Löschen ist keines mehr in der Datei, nach dem Ändern keines, das zum alten Text gehört; Verfasser und Antworten bleiben dann stehen. Das gilt auch zusammen mit Drehen, Verschieben und Löschen von Seiten.
- **Geschützte Dateien:** .NET entschlüsselt 66 Fassungen mit Notizen, für RC4, AES-128 und AES-256, und findet die richtigen Texte. Ohne Passwort steht kein Text einer Notiz lesbar darin.
- **Verfälschte Dateien:** 4.000 Fassungen von Dateien mit Notizen in den Tests, 4.000 aus dem Testkorpus und 3.000 der nachgebauten Acrobat-Dateien. Blatt liest, ändert und löscht darin; nichts stürzt ab, und die langsamste brauchte 0,9 s.
- **Jedes Bild:** Der Pixeltest setzt, schreibt, zieht, ändert und löscht jetzt auch Notizen, während er scrollt, zoomt und dreht, und jede Seite hat eine Notiz und eine Markierung ohne eigenes Bild. In den drei Durchläufen waren 0 von 65.305 Bildern falsch. Ausgenommen sind die Karte und der Zettel, der noch nicht im Dokument steht; beides war in 5.382 Bildern zu sehen.
- **Im Fenster, über Fensternachrichten und mit Kopien:** lesen mit Klick und M, auch ohne „Bearbeiten“, lange Texte, 300 Antworten, leere Notizen; setzen mit Maus und Tastatur, mehrzeilig, mit Umlauten, chinesischen Zeichen und Emoji; Buchstaben wie H und U beim Schreiben; speichern mitten im Schreiben; ziehen, Pfeiltasten, Doppelklick, Text leeren mit der Frage nach den Antworten und Abbruch; gesperrte Notizen; Kommentare an Markierungen; alle neuen Einträge im Kontextmenü; gedrehte Seite, gescannte Zeitschrift, 500 % Zoom, Karte am Rand der Seitenleiste; speichern, rückgängig machen und wieder speichern (danach ist die Datei Byte für Byte die alte); geschützte Datei mit Passwort, geschlossen mitten im Schreiben; alle drei Verbote; Fenster mit 750 Pixeln Breite.
- **Nichts geht unterwegs verloren:** Tests bedienen die ganze App ohne Bildschirm (`app/headless`). Sie schließen das Fenster oder öffnen ein anderes Dokument, während jemand schreibt, einen Text mit Antworten geleert hat, gespeichert oder gedruckt wird. Die Abläufe mit Schließen, Öffnen und Speichern sind auch im Fenster geprüft.
- **Drucken:** Ein Test druckt ein nicht gespeichertes Dokument mit einer neuen Notiz und einer fremden ohne Bild auf einen gedachten Drucker und findet beide auf der richtigen Seite.
- **Dateigleichheit:** Alle anderen Änderungen (drehen, löschen, verschieben, markieren, umfärben) ergeben im Testkorpus dieselben Bytes wie vor diesem Schritt. Verglichen sind die unverschlüsselten Dateien; in den anderen steckt jedes Mal neuer Zufall.

Selbst prüfen:

```powershell
cargo run --release -p blatt-pdf --example corpus -- notes --out C:\temp\noted corpus
```

```powershell
powershell -ExecutionPolicy Bypass -File tools\check-with-windows.ps1 -Changed C:\temp\noted -Corpus corpus -Notes
```

```powershell
cargo run --release -p blatt-app --features bench -- --bench-note datei.pdf
```

Das letzte schreibt Kopien in den Ordner für temporäre Dateien (`blatt-bench-….pdf`). Die geöffnete Datei bleibt, wie sie ist.

## Bekannte Lücken

**Nicht geprüft**

- **Echte Dateien aus Acrobat, Vorschau oder anderen Programmen.** Nachgebaut ist die Datei nach dem Standard und nach dem, was über Acrobat bekannt ist. Auch wie Acrobat, Edge und Firefox die Notizen von Blatt zeigen, kommt erst in Schritt 31 dran.
- **Linux und macOS:** nicht übersetzt und nicht ausprobiert. Eigenen Code je System gibt es in diesem Schritt nicht.
- **Ein echter Screenreader.** Karte, Feld und Knöpfe haben Namen, und die Karte meldet sich, wenn sie erscheint.
- **Eingabehilfen** für Chinesisch oder Japanisch, Touch und Stift, das helle Aussehen der neuen Teile und Bildschirme mit anderer Skalierung.
- **Drucken durch den Dialog** mit Notizen.

**Fehlt**

- **Kommentare beantworten** ist nicht Teil von 0.2.
- **Text von der Karte kopieren** geht nur, während man schreibt. Fremde Kommentare lassen sich also lesen, aber nicht kopieren.
- **Suche:** Strg+F findet den Text auf den Seiten, nicht den in Notizen.
- **Kommentare an anderen Anmerkungen,** etwa an einem Rechteck oder einem Stempel, zeigt Blatt nicht.
- **Ob eine Markierung einen Kommentar hat,** sieht man erst, wenn die Maus darüber zur Hand wird, oder mit M.
- **Notizen aus anderen Programmen auf gedrehten Seiten** liegen auf der Seite, wenn sie ein eigenes Bild haben. hayro beachtet `NoRotate` nicht.
- **Auf eine andere Seite ziehen** geht nicht, weil eine Anmerkung zu ihrer Seite gehört.
- **Ersatzbilder liegen obenauf,** auch wenn in der Datei danach noch etwas kommt. Zu sehen ist das nur, wo sich Anmerkungen überlappen.
- **Das alte Bild einer verschobenen Notiz** bleibt stehen, bis die Seite neu gezeichnet ist, weil Blatt nicht weiß, was darunter liegt. In Textdokumenten sind das ein paar Hundertstelsekunden, bei Scans gut eine Zehntelsekunde.
