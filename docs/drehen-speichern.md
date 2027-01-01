# Seiten drehen, rückgängig machen, speichern

Stand: 30. Dezember 2026 · Schritt 22 aus dem [Fahrplan](fahrplan.md), geplant in [bearbeiten.md](bearbeiten.md)

Blatt dreht Seiten, einzeln oder mehrere auf einmal, macht das rückgängig und speichert es in dieselbe oder eine andere Datei. Es ist der erste Schritt, in dem Blatt eine PDF verändert. Auf seinem Gerüst bauen die nächsten auf.

Kurzfassung: Eine gedrehte Seite steht im nächsten Bild, im Median nach 2 bis 4 ms. In Textdokumenten ist sie nach 9 bis 21 ms neu gezeichnet, gefordert waren 50 ms. Speichern dauert bei 18 MB 18 ms statt der erlaubten 200. Start und Bildrate sind so wie vorher. Bricht das Speichern ab, bleibt das Original heil. Der PDF-Leser von Windows zeigt die gespeicherten Dateien richtig gedreht. Verschlüsselte Dateien ließen sich damals nicht ändern, das geht seit [Schritt 28](verschluesselt-speichern.md). Unter Linux und macOS ist nichts davon ausprobiert.

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Bearbeiten ein- und ausschalten | E, Stift in der Leiste, Menü „Edit“ |
| Seite nach rechts, nach links drehen | R, Umschalt+R, Knöpfe in der Leiste, Rechtsklick auf eine Miniatur |
| Mehrere Seiten auswählen | in den Miniaturen Strg+Klick, Umschalt+Klick, Rechtsklick „Select all pages“ |
| Auswahl der Seiten aufheben | Klick ohne Taste, Esc |
| Rückgängig, Wiederholen | Strg+Z, Strg+Y oder Strg+Umschalt+Z, Knöpfe, Menü |
| Speichern | Strg+S, Knopf „Save“, Menü |
| Speichern unter | Strg+Umschalt+S, Menü „Save as…“ |

- **Bearbeiten** blendet eine zweite Leiste ein und öffnet die Miniaturen. Beim Ausschalten steht die Seitenleiste wieder wie vorher. Was geändert ist, bleibt geändert.
- **Gedreht wird,** was in den Miniaturen ausgewählt ist, sonst die aktuelle Seite. Die Leiste sagt, welche das ist: „Page 3“ oder „3 pages selected“.
- **Die Ansicht** dreht die Seite um die Mitte des Fensters. Stand die Seite an ihrem Anfang, bleibt sie dort. „Ganze Seite“ und „Seitenbreite“ passen sich neu an, wenn die aktuelle Seite gedreht wurde.
- **Rückgängig** geht auch nach dem Speichern und auch, wenn die Leiste zu ist. Ist die Seite nicht im Blick, springt Blatt hin.
- **Ungespeichertes** zeigt ein Punkt vor dem Dateinamen, in der Leiste und in der Titelzeile des Fensters.
- **Schließen und eine andere Datei öffnen:** Gibt es Ungespeichertes, fragt Blatt: „Save“, „Don’t save“ oder „Cancel“. Nach dem Speichern geht es von selbst weiter.
- **Drucken** nimmt den Stand im Fenster, auch ungespeichert.

### Wenn es nicht einfach geht

| Datei | Was Blatt tut |
| --- | --- |
| verbietet das Ändern der Seiten | Die Werkzeuge für Seiten bleiben aus: „The author of this document does not allow changing its pages“. Anmerkungen sind ein eigenes Recht, siehe [text-markieren.md](text-markieren.md#verbote). Ist beides verboten, bleibt Bearbeiten ganz aus. Mit dem Passwort des Eigentümers gilt das Verbot nicht |
| verschlüsselt | geht wie jede andere und bleibt geschützt, siehe [verschluesselt-speichern.md](verschluesselt-speichern.md). Nur wenn Blatt die Verschlüsselung nicht sicher kennt, bleibt Bearbeiten aus. Eine Kopie mit „Save as…“ geht auch dann, sie ist Byte für Byte gleich |
| zu stark beschädigt | Bearbeiten bleibt aus. Betrifft im Testkorpus eine Datei |
| beschädigt | Vor dem ersten Speichern sagt Blatt, dass es die Datei ganz neu schreibt und dabei repariert, und bietet eine Kopie an |
| digital signiert | Vor dem ersten Speichern warnt Blatt, dass die Signatur danach als ungültig gelten kann, und schlägt eine Kopie vor |
| schreibgeschützt, ohne Rechte im Ordner, Platte voll, in einem anderen Programm geöffnet | Blatt nennt den Grund und bietet „Save as…“ an. Die Änderungen bleiben |
| inzwischen von einem anderen Programm geändert | Blatt überschreibt nicht, sondern fragt: Kopie, ersetzen oder abbrechen |

## So funktioniert es

```
geöffnete Datei ──┬─→ Text, Suche, Links, Gliederung ─→ umgerechnet auf die gedrehte Seite
                  │
Änderungen ───────┴─→ blatt-pdf ─→ Bytes ─┬─→ hayro ─→ Kacheln
                                          └─→ Strg+S ─→ zweite Datei ─→ Austausch
```

### Vom Klick zum Bild

1. **Sofort,** im nächsten Bild: Der Viewer-Kern dreht die Kacheln, die er von der Seite hat, und ordnet die Seiten neu an. Die Miniatur dreht sich mit.
2. **Im Hintergrund** rechnet `blatt-pdf` aus der geöffneten Datei und allen Änderungen die neuen Bytes aus, und hayro öffnet sie.
3. **Danach** zeichnet hayro die gedrehten Seiten neu, und ihre Kacheln ersetzen die mitgedrehten. Alle anderen Seiten behalten ihre Bilder.

Man sieht die gedrehte Seite also, bevor sie neu gezeichnet ist. Bei Text unterscheiden sich beide Bilder nur in der Kantenglättung, bei Scans kaum. Leere Flächen gibt es dazwischen nur, wo vorher noch nichts gezeichnet war, etwa wenn eine stark vergrößerte Seite nach dem Drehen eine andere Ecke zeigt; dort springt das grobe Seitenbild ein.

Kommt die nächste Drehung, bevor die letzte fertig ist, lässt der Hintergrund die Zwischenstände aus. Aufträge für Seiten, deren neue Fassung noch fehlt, hält die App zurück.

### Warum der Text nicht neu gelesen wird

Text, Treffer, Links und Gliederung kommen weiter aus der Datei, wie sie geöffnet wurde. Ihre Positionen rechnet `turns.rs` auf die gedrehte Seite um, und die Maus umgekehrt. Dadurch bleibt eine Suche mit tausend Treffern stehen, die Auswahl auch, und nach dem Drehen muss nichts warten. Dieselben Positionen braucht `blatt-pdf` für Markierungen (Schritt 24).

### Speichern

1. **Prüfen:** `blatt-pdf` öffnet das Ergebnis noch einmal und vergleicht die Seitenzahl.
2. **Schreiben** in eine zweite Datei im selben Ordner (`~blatt-….tmp`) und warten, bis sie auf der Platte ist.
3. **Austauschen** in einem Schritt, den nichts unterbrechen kann.

Bis zum letzten Schritt ist das Original unberührt. Geht vorher etwas schief, räumt Blatt die zweite Datei weg. Nur wenn das Programm selbst mitten im Schreiben beendet wird, bleibt sie liegen und lässt sich löschen.

- **Angehängt oder neu geschrieben:** Angehängt wird immer an die Datei, wie sie geöffnet wurde. Zehnmal speichern macht sie also nicht zehnmal größer. Neu geschrieben wird bei beschädigten Dateien und nach dem [Löschen](seiten-loeschen.md#speichern).
- **Was erhalten bleibt:** Zugriffsrechte, das Erstelldatum, Attribute wie „versteckt“ und der Vermerk, dass die Datei aus dem Internet stammt. Zeigt der Pfad auf eine Verknüpfung des Dateisystems, wird deren Ziel ersetzt.
- **Fremde Änderungen** erkennt Blatt an Größe und Änderungszeit, beim Beginn und noch einmal direkt vor dem Austausch.
- **Kurz belegt:** Virenscanner und Programme für die Cloud öffnen neue Dateien sofort. Dann versucht Blatt den Austausch bis zu eine Sekunde lang erneut.

### Startweg

Beim Öffnen einer Datei kommt nur hinzu, dass Blatt sich Größe und Änderungszeit merkt. Die Datei für `blatt-pdf` zu lesen, dauert bis zu 70 ms und geschieht im Hintergrund, wenn man zum ersten Mal das Bearbeiten einschaltet.

## Aufbau

| Ort | Aufgabe |
| --- | --- |
| `blatt-doc` | `History` hält jetzt den Zustand selbst, damit nichts an ihr vorbei geändert wird. `RotatePages` dreht mehrere Seiten in einem Schritt. `moment` und `mark_saved_at`: Gespeichert ist der Stand vom Beginn des Speicherns, auch wenn der Nutzer inzwischen weitergemacht hat |
| `blatt-view` | `Viewer::revise` tauscht das Aussehen einzelner Seiten aus. Jede Kachel kennt die Fassung ihrer Seite; Ergebnisse einer alten Fassung verfallen |
| `blatt-pdf` | neu: `is_signed`, `is_damaged` |
| `blatt-text` | `Permissions::arrange`: ob sich Seiten ändern lassen (Bit 4 oder 11) |
| `blatt-save` | neue Crate: ersetzt eine Datei in einem Schritt und merkt, wenn sie jemand anders geändert hat |
| `blatt-dialog` | `FileDialog::save`: der Speichern-Dialog von Windows |

| Modul in `blatt-app` | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `edits` | Änderungen eines Dokuments, Hintergrund-Thread für die neuen Bytes, Warnungen | nein |
| `versions` | das Dokument in seiner neuesten Fassung für alle Render-Threads | nein |
| `turns` | rechnet Positionen zwischen Datei und Fenster um | nein |
| `page_set` | ausgewählte Miniaturen | nein |
| `saving` | ein Speichervorgang auf eigenem Thread | nein |
| `app/edit`, `app/save` | Modus, Drehen, Rückgängig; Fragen und was danach weitergeht | ja |
| `ui/edit-bar.slint`, `QuestionDialog` | die zweite Leiste, die Fragen | – |

**Für die nächsten Schritte:** Eine neue Änderung braucht ein `Command` in `blatt-doc`, ihre Übersetzung in `edits::changes` und einen Aufruf von `App::edit`. Austausch, Rückgängig, Speichern und Fragen kommen dann von selbst. Ändert sich nur der Inhalt einer Seite, übergibt man `Viewer::revise` null Vierteldrehungen, und das alte Bild bleibt stehen, bis das neue da ist. Welche Seite im Fenster welche der Datei ist, sagt seit Schritt 23 `page_map`, siehe [seiten-loeschen.md](seiten-loeschen.md#seitenzuordnung).

**`unsafe`** steht jetzt auch in `blatt-save`, für zwei Aufrufe, die Zugriffsrechte unter Windows kopieren. Ohne sie bekäme die neue Datei die Rechte des Ordners, und eine private Datei könnte für andere lesbar werden. Ein neues fremdes Paket gibt es nicht.

**Mindestbreite:** Das Fenster ist jetzt mindestens 750 statt 620 logische Pixel breit. Die Leiste hat einen Knopf mehr, und bei Dokumenten mit Seitennamen war sie schon vorher am rechten Rand abgeschnitten.

## Messwerte

Core i9-12900KF, RTX 5090, 2560×1440 bei 280 Hz, NVMe-SSD, Fenster 1000×900 Pixel, Release-Build mit LTO. Der Rechner ist deutlich schneller als der, von dem die Werte in den älteren Dokumenten stammen; vergleichbar sind nur Zahlen aus derselben Tabelle.

### Drehen

Zeit vom Befehl in der App, bis das Bild fertig gezeichnet ist, Median (längste) aus 12 Drehungen der aktuellen Seite bei 113 %. Der Weg von der Taste zur App und vom Bild zum Bildschirm kommt dazu:

| Datei | im nächsten Bild | neue Bytes sind da | neu gezeichnet |
| --- | ---: | ---: | ---: |
| `text-100` | 4,1 ms (4,5) | 2,3 ms | 9,3 ms (10,1) |
| `irs-p17-2023`, 142 Seiten | 2,8 ms (4,2) | 3,5 ms | 12,7 ms (16,0) |
| Haushaltsanhang, 1.298 Seiten, 15 MB | 2,8 ms (3,7) | 11,0 ms | 21,1 ms (33,0) |
| Zeitschrift, gescannt, 18 MB | 2,6 ms (3,0) | 4,4 ms | 135 ms (141) |
| `derived-maidr-shifted-xref`, beschädigt, wird jedes Mal neu geschrieben | 3,7 ms (5,3) | 5,5 ms | 21,5 ms (25,4) |
| 250 Scans, 500 MB | 3,0 ms (4,4) | 108 ms | 116 ms (128) |

- **Weiße Flächen** gab es dabei in keinem Bild, auch nicht beim Rückgängigmachen.
- **Alle Seiten auf einmal** drehen dauert kaum länger: 1.298 Seiten stehen nach 3,7 ms gedreht da und sind nach 28 ms neu gezeichnet.
- **Bei Scans** kostet das Entpacken des Bildes die Zeit. Man sieht so lange das mitgedrehte.

### Speichern

Vom Auftrag bis zur Meldung, mit dem Warten auf die Platte. Median aus 7 Kopien in einen anderen Ordner; Strg+S nimmt denselben Weg:

| Datei | Größe | Zeit |
| --- | ---: | ---: |
| `text-100` | 0,4 MB | 5 ms |
| `irs-p17-2023` | 3 MB | 9 ms |
| Haushaltsanhang | 15 MB | 23 ms |
| Zeitschrift, gescannt | 18 MB | 18 ms |
| 250 Scans | 500 MB | 345 ms |

### Start und Bildrate

Beide Programme liefen abwechselnd, „vorher“ ist `main` (0b858d1). Start: `--startup`, je 9 Läufe nach einem verworfenen, Median (Spanne).

| | text-100 vorher | nachher | `irs-p17-2023` vorher | nachher |
| --- | --- | --- | --- | --- |
| Erstes Bild, bereits scharf | 157 ms (156–164) | 157 ms (154–160) | 157 ms (156–157) | 156 ms (155–160) |
| Fenster sichtbar | 170 ms (169–177) | 170 ms (167–174) | 169 ms (168–170) | 169 ms (167–172) |
| Privater Speicher | 104 MB | 104 MB | 122 MB | 123 MB |

Bildrate: `--bench`, je 3 Läufe, Median. „Arbeit“ ist die mittlere Rechenzeit des UI-Threads je Bild.

| | `irs-p17-2023`: Bilder/s vorher | nachher | Arbeit vorher | nachher | text-100: Bilder/s vorher | nachher | Arbeit vorher | nachher |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Scrollen, 1,5 px/pt | 236 | 236 | 0,21 ms | 0,21 ms | 237 | 237 | 0,19 ms | 0,18 ms |
| Zoomstufen | 232 | 232 | 0,22 ms | 0,22 ms | 232 | 232 | 0,17 ms | 0,17 ms |
| Scrollen, 2,93 px/pt | 235 | 236 | 0,22 ms | 0,19 ms | 235 | 236 | 0,17 ms | 0,18 ms |
| Schnelles Scrollen | 240 | 242 | 0,22 ms | 0,20 ms | 241 | 240 | 0,18 ms | 0,22 ms |
| Schnelle Zoomfolge | 231 | 234 | 0,22 ms | 0,18 ms | 233 | 233 | 0,20 ms | 0,21 ms |
| Privater Speicher am Ende | 432 MB | 438 MB | – | – | 401 MB | 401 MB | – | – |

Nach diesen Messungen hat sich nur noch geändert, was Blatt beim Beenden im Bearbeiten-Modus merkt, und die Mindestbreite.

Verpasst (über 12,5 ms) hat keine Fassung ein Bild. Durch 1.298 gedrehte Seiten scrollt Blatt mit 238 Bildern/s.

### Speicher

Gemessen mit der Datei von 500 MB:

| | Privater Speicher |
| --- | ---: |
| offen, unverändert | 593 MB |
| mit Änderungen | 1.118 MB |
| Höchstwert, während eine neue Fassung entsteht | 1.643 MB |

Solange es Änderungen gibt, liegt die Datei also zweimal im Speicher, wie im Plan vermutet. Neu ist der dritte Teil: Bis die neue Fassung übernommen ist, gibt es für rund 0,1 s auch die alte noch. Sind alle Änderungen zurückgenommen, sind es wieder 634 MB.

### Selbst nachmessen

```powershell
cargo run --release -p blatt-app --features bench -- --bench-edit datei.pdf
```

Das dreht, macht rückgängig und speichert Kopien in den Ordner für temporäre Dateien (`blatt-bench-….pdf`). Die geöffnete Datei bleibt, wie sie ist.

## Geprüft

- **Abbruch mitten im Speichern:** Ein Test beendet einen Prozess 40-mal, während er ununterbrochen abwechselnd zwei Dateien von 3 und 5 MB speichert. 30 Abbrüche trafen mitten ins Schreiben. Jedes Mal lag danach eine ganze Datei da, die alte oder die neue.
- **Weitere Fehler, als Tests:** volle Platte (vom Test gemeldet, nicht mit einer wirklich vollen Platte), Datei in einem anderen Programm offen, schreibgeschützt, Ordner ohne Rechte, Ordner fehlt, fremde Änderung vor und während des Schreibens. Das Original blieb überall gleich, und keine zweite Datei blieb liegen. Zugriffsrechte, Erstelldatum, Attribute und Herkunftsvermerk bleiben erhalten.
- **Testkorpus:** Von den 100 Dateien ließen sich 87 über den Code der App drehen und speichern, 4 davon beschädigt und repariert, 2 signiert. 7 sind verschlüsselt (2 davon verbieten Änderungen), 1 ist zu stark beschädigt, 5 öffnen nicht oder nur mit Passwort.
- **Mit dem PDF-Leser von Windows:** 78 der 87 gespeicherten Dateien zeigen die erste Seite eindeutig um 90° nach rechts gedreht. Bei 6 stimmen die Maße, die Richtung ist auf der Seite nicht zu erkennen, etwa weil sie leer ist. 2 Dateien öffnet Windows schon im Original nicht, eine erst nach der Reparatur. Letzte Seiten, die nicht gedreht wurden, sind gleich geblieben (22 von 23, eine ist nicht zu unterscheiden). Dazu drei Dateien, die das Fenster selbst gespeichert hat.
- **Jedes Bild:** Der Pixeltest dreht jetzt auch, macht rückgängig, zoomt und scrollt dabei, mit Treffern und Auswahl. In den drei Durchläufen waren 0 von 45.475 Bildern falsch. Verglichen wird mit dem, was der Viewer-Kern verlangt; ob er die Seiten richtig dreht, prüfen die Einheitstests.
- **Im Fenster, über Fensternachrichten:** alle neuen Tasten; alle Knöpfe der zweiten Leiste; Kontextmenü der Miniaturen; Auswahl mit Strg+Klick, Umschalt+Klick und „Select all pages“; Suche, Auswahl, Link und Gliederung auf gedrehten Seiten; „Ganze Seite“, „Seitenbreite“, zwei Seiten, Blättern; Speichern, „Save as…“ ohne Endung, dann schreibgeschützt und wieder frei; Schließen mit und ohne Änderungen; eine Datei, die öffnet, während man noch dreht; signierte, beschädigte, verschlüsselte, verbietende und zu stark beschädigte Dateien; Fenster mit 690 × 320 Pixeln. Benutzt wurden nur Kopien. Dabei ging ab und zu ein nachgestellter Klick verloren, auf `main` genauso oft (1 bis 2 von 24).
- **Drucken:** Ein Test druckt eine gedrehte, nicht gespeicherte Seite auf einen gedachten Drucker und prüft das Format.
- **Der Speichern-Dialog:** Vier Tests bedienen echte Dialoge, auch die Frage, ob eine vorhandene Datei ersetzt werden soll. Sie laufen nur auf Anforderung:

```powershell
cargo test -p blatt-dialog -- --ignored
```

Den Korpus und Windows prüft man so. Zuerst dreht und speichert der Test jede Datei als Kopie:

```powershell
$env:BLATT_CORPUS = "$PWD\corpus"; $env:BLATT_SAVED = "C:\temp\saved"; cargo test -p blatt-app the_first_page_of_every -- --ignored --nocapture
```

```powershell
powershell -ExecutionPolicy Bypass -File tools\check-saved-with-windows.ps1 -Saved C:\temp\saved -Original corpus
```

## Bekannte Lücken

**Nicht geprüft**

- **Linux und macOS:** nichts davon wurde dort übersetzt oder ausprobiert. Die App-Teile ohne Windows ließen sich hier probeweise übersetzen, die Unix-Teile von `blatt-save` nicht.
- **Eine wirklich volle Platte, ein Stromausfall, Netzlaufwerke und Cloud-Ordner.**
- **Andere PDF-Programme** als das von Windows. Das ist für Schritt 31 geplant.
- **Was andere Programme zu den Signaturen sagen,** nachdem Blatt gespeichert hat.
- **Das Menü** oben links: Die neuen Einträge rufen dieselben Befehle auf wie Tasten und Knöpfe, angeklickt hat sie niemand.
- **Drucken durch den Dialog** mit Änderungen, ein echter Screenreader, das helle Aussehen der neuen Teile und Bildschirme mit anderer Skalierung.

**Fehlt**

- **Beim Abmelden oder Herunterfahren** von Windows fragt Blatt nicht. Ungespeichertes geht dann verloren, bis Schritt 30 es wiederherstellt.
- **Harte Links** werden beim Speichern getrennt, und weitere benannte Datenströme (NTFS) sowie erweiterte Attribute unter Linux und macOS gehen verloren.
- **Das Änderungsdatum in der PDF** bleibt das alte, siehe [pdf-schreiben.md](pdf-schreiben.md#bekannte-lücken).
- **Viermal gedreht** gilt als geändert, obwohl die Seite wieder steht wie vorher.
- **Während ein Dokument auf eine sehr langsame Platte schreibt,** sieht man das nur bei eingeschaltetem Bearbeiten („Saving…“).
