# Seiten löschen und verschieben

Stand: 31. Dezember 2026 · Schritt 23 aus dem [Fahrplan](fahrplan.md), geplant in [bearbeiten.md](bearbeiten.md)

In den Miniaturen lassen sich Seiten löschen und verschieben, einzeln oder mehrere auf einmal, mit Maus und Tastatur. Alles lässt sich rückgängig machen, auch nach dem Speichern.

Kurzfassung: Gelöscht oder verschoben ist nach 1 bis 3 ms, also im nächsten Bild, und zwar scharf, weil die Seiten ihre fertigen Bilder mitnehmen. Suche, Links, Gliederung, Seitennamen und Lesestelle stimmen danach, auch nach Rückgängig, Speichern und erneutem Öffnen. Beim Speichern verschwindet alles, was die Datei über eine gelöschte Seite weiß, nicht nur ihr Inhalt. Ein Lauf über den Testkorpus findet davon nichts mehr, und der PDF-Leser von Windows zeigt alle Dateien mit richtiger Seitenzahl und Reihenfolge. Start, Bildrate und Drehen sind so schnell wie vorher. Unter Linux und macOS ist nichts davon ausprobiert.

## Bedienung

Alles gilt, solange „Bearbeiten“ an ist (E). Gemeint ist, was in den Miniaturen ausgewählt ist, sonst die aktuelle Seite.

| Aktion | Eingabe |
| --- | --- |
| Löschen | Entf, Papierkorb in der Leiste, Rechtsklick auf eine Miniatur |
| Verschieben mit der Maus | Miniatur ziehen; eine orange Linie zeigt, wohin die Seiten kommen |
| Um einen Platz verschieben | Alt+Pfeil hoch, Alt+Pfeil runter, Pfeile in der Leiste, Rechtsklick |
| An den Anfang, ans Ende | Alt+Pos1, Alt+Ende, Rechtsklick |
| Ziehen abbrechen | Esc |
| Mehrere Seiten auswählen | Strg+Klick, Umschalt+Klick, Rechtsklick „Select all pages“ |
| dasselbe mit der Tastatur, wenn die Miniaturen angewählt sind | Umschalt+Pfeiltasten; Strg+Pfeiltasten und Strg+Leertaste für einzelne; Strg+A |

- **Ziehen:** Wer eine ausgewählte Seite zieht, zieht alle ausgewählten. Eine andere Seite geht allein mit. Die gezogenen Seiten werden blass, am Mauszeiger steht, wie viele es sind. Fehlt die Linie, bliebe alles, wie es ist.
- **Am Rand** der Liste scrollt sie mit, schneller, je näher die Maus dem Rand kommt oder je weiter sie draußen ist.
- **Verteilt ausgewählte Seiten** stehen nach dem Verschieben beieinander, in ihrer Reihenfolge.
- **Nach dem Löschen** steht unten, wie viele Seiten weg sind und wie sie wiederkommen. Entf ist schnell versehentlich gedrückt.
- **Die letzte Seite** lässt sich nicht löschen, und auch nicht alle auf einmal: „A document has to have at least one page“.
- **Die Ansicht** bleibt, wo sie ist. Wird die Seite gelöscht, die man gerade liest, steht dort die nächste. Wird sie verschoben, geht die Ansicht mit.
- **Rückgängig** springt zu den zurückgeholten oder zurückverschobenen Seiten, wenn man sie nicht sieht.
- **Verbote** wirken wie beim [Drehen](drehen-speichern.md#wenn-es-nicht-einfach-geht).
- **Entf** gilt seit [Schritt 24](text-markieren.md) zuerst einer ausgewählten Markierung. Gleich danach und mit einem Werkzeug zum Markieren in der Hand löscht es keine Seite.
- **Geschützte Dateien** gehen wie alle anderen und bleiben geschützt, siehe [verschluesselt-speichern.md](verschluesselt-speichern.md).

### Was mit den Seiten mitgeht

| Teil | Verhalten |
| --- | --- |
| Suche und Trefferliste | Treffer zählen in der neuen Reihenfolge. Die auf gelöschten Seiten fehlen und kommen mit der Seite zurück, ohne neu zu suchen |
| Ausgewählter Text | bleibt ausgewählt, solange seine Seiten beieinander bleiben, und wird in der neuen Reihenfolge kopiert |
| Links und Gliederung | führen zur selben Seite wie vorher. Links zu gelöschten Seiten sind keine mehr |
| Gliederungspunkte gelöschter Seiten | verschwinden, und ihre Unterpunkte rücken an ihre Stelle |
| Links wie „nächste Seite“ | richten sich nach der neuen Reihenfolge |
| Seitennamen („iv“, „A-3“) | bleiben an ihrer Seite, denn so steht es darauf gedruckt. Einfache Nummern zählen neu durch |
| Vor und Zurück | überspringt gelöschte Seiten und kennt sie wieder, sobald sie zurück sind |
| Lesestelle in „Zuletzt geöffnet“ | gilt für die Datei auf der Platte. Wer Änderungen verwirft, landet beim nächsten Öffnen trotzdem richtig |
| Drucken | druckt die Seiten wie im Fenster, auch ungespeichert |

## So funktioniert es

### Seitenzuordnung

Bisher war Seite 5 im Fenster auch Seite 5 der Datei. Jetzt gibt es zwei Zählungen, und `page_map` rechnet zwischen ihnen um:

- **Wie das Fenster zählt:** Layout, Kacheln, Miniaturen, Treffer, ausgewählter Text, Seitenauswahl.
- **Wie die geöffnete Datei zählt:** alles, was aus ihr gelesen wird: Text, Links, Gliederung, Seitennamen. Umgerechnet wird dort, wo es ankommt oder benutzt wird.

Verschiebt oder löscht jemand Seiten, sagt `Moves`, wohin jede gegangen ist, und jeder Teil des Fensters zieht mit seinen Seiten um. Neu gelesen wird nichts.

### Vom Tastendruck zum Bild

Der Ablauf ist der aus [drehen-speichern.md](drehen-speichern.md#vom-klick-zum-bild). Neu ist, dass die Seiten ihre fertigen Bilder an den neuen Platz mitnehmen. Verschobene Seiten stehen deshalb im nächsten Bild scharf da. Gezeichnet wird nur, was vorher noch nicht zu sehen war.

Ein Bild, das noch in Arbeit ist, während die Seiten umziehen, darf nicht auf der falschen Seite landen. Dafür zählt der Viewer-Kern seine Änderungen durch: Zwei Seiten, die nacheinander am selben Platz stehen, haben nie dieselbe Nummer, und ein verspätetes Bild verfällt.

### Speichern

Nach dem Verschieben hängt Blatt nur an. Nach dem Löschen schreibt es die Datei neu, damit nichts von den Seiten übrig bleibt. `blatt-pdf` entfernt außer der Seite selbst:

| Was | Einzelheiten |
| --- | --- |
| Links, Sprünge beim Öffnen, benannte Ziele | alle, die zu einer gelöschten Seite führen. Auch die Namen, denn sie enthalten oft die Überschrift |
| Gliederung | der ganze Eintrag. Seine Unterpunkte rücken auf, wie im Fenster |
| Formular | Felder mit Namen, Hilfetext und Wert. Ein Feld auf mehreren Seiten geht erst mit der letzten |
| XFA | der ganze zweite Teil eines Formulars. Er beschreibt alle Seiten noch einmal mit ihrem Text; die normalen Felder bleiben |
| Struktur für Screenreader | Elemente ohne verbliebenen Inhalt. Wer nur einen Teil verloren hat, etwa ein Absatz über zwei Seiten, verliert seinen Ersatztext: Niemand kann sagen, welche Wörter zur gelöschten Seite gehören |
| Gemeinsame Ressourcen | Bilder und Textstücke, die in einer Liste für alle Seiten stehen, aber von keiner verbliebenen benutzt werden |
| Seitennamen | neu geschrieben für die neue Reihenfolge, auch beim Anhängen |
| Private Daten anderer Programme, Artikel-Fäden, Vorschaubilder in den Metadaten | Illustrator legt dort zum Beispiel die ganze Datei noch einmal ab |

**Was bleibt:** Titel, Autor, Stichwörter und eigene Zusatzfelder des Dokuments, angehängte Dateien und Skripte. Sie gehören zum ganzen Dokument. Heißt der Titel wie die Überschrift einer gelöschten Seite, steht er weiter in der Datei.

**Links, die ihre Seite nur mit einer Nummer nennen,** würden nach dem Verschieben falsch führen. Blatt findet sie beim Speichern und schreibt solche Dateien neu. Im Testkorpus gibt es keine.

### Wiederholen nach einem zurückgenommenen Schritt

Lässt sich eine Änderung nicht in die Datei schreiben, nimmt Blatt sie zurück. Bisher blieb dabei stehen, was sich noch wiederholen ließ. Beim Drehen war das harmlos. Nach dem Verschieben hätte „Wiederholen“ aber eine andere Seite gelöscht als die, die der Nutzer gemeint hatte. `History::withdraw` leert den Stapel jetzt; zwei Tests halten das fest.

## Aufbau

| Ort | Aufgabe |
| --- | --- |
| `blatt-doc` | `DeletePages`, `MovePages`: mehrere Seiten in einem Schritt, und zurück |
| `blatt-view` | `Viewer::revise` nimmt jetzt auch, wo jede Seite vorher war (`Revisions`) |
| `blatt-pdf` | `traces` mit je einem Modul für Ziele, Gliederung, Formular, Struktur, Ressourcen und Seitennamen; `value` für Werte, die anders sind als im Original |
| `blatt-text` | `Target::Step`: Links wie „nächste Seite“ haben kein festes Ziel mehr |

| Modul in `blatt-app` | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `page_map` | rechnet zwischen Fenster und Datei um, und zwischen vorher und nachher | nein |
| `app/pages` | auswählen, löschen, verschieben, ziehen | nein |
| `app/edit` | bringt nach jeder Änderung alles in Einklang | ja |

**Für die nächsten Schritte:** Wer etwas je Seite merkt, das den Umzug überstehen soll, meldet es in `App::rearrange_pages` an. Eingefügte Seiten (Schritt 29) brauchen in `PageRef::source` Nummern, die es in der geöffneten Datei nicht gibt; `PageMap` und `Moves` kommen damit zurecht, `blatt-pdf` noch nicht.

Neue Pakete gibt es nicht. `blatt-pdf` benutzt `blatt-text` für seine Tests.

## Messwerte

Rechner und Verfahren wie in [drehen-speichern.md](drehen-speichern.md#messwerte), Release-Build mit LTO.

### Löschen und verschieben

Zeit vom Befehl in der App, bis alles im Blick scharf ist, Median (längste) aus 9 Durchgängen bei 113 %. „Neue Bytes“ ist die Zeit, bis `blatt-pdf` und hayro im Hintergrund so weit sind:

| Datei | Löschen | Verschieben | Löschen rückgängig | Neue Bytes |
| --- | ---: | ---: | ---: | ---: |
| 100 Seiten Text | 1,5 ms (3,9) | 0,9 ms (1,8) | 4,4 ms (7,8) | 1,5 ms |
| `irs-p17-2023`, 142 Seiten | 2,6 ms (3,8) | 0,9 ms (2,2) | 16 ms (17) | 4,7 ms |
| Haushaltsanhang, 1.298 Seiten, 15 MB | 1,7 ms (5,2) | 1,0 ms (2,4) | 29 ms (30) | 17 ms |
| Zeitschrift, gescannt, 18 MB | 224 ms (340) | 0,8 ms (1,7) | 224 ms (344) | 4,7 ms |

- **Eine zurückgeholte Seite** muss neu gezeichnet werden. So lange ist sie weiß, bei Text für höchstens zwei Bilder eines Monitors mit 60 Hz, bei Scans sichtbar länger.
- **Nach dem Löschen** rückt von unten eine Seite nach. Meist ist sie schon vorbereitet. Bei Scans dauert das Vorbereiten länger als die Pause zwischen zwei Löschungen in dieser Messung.

### Speichern

| Datei | gedreht oder verschoben | ohne eine Seite, neu geschrieben |
| --- | ---: | ---: |
| 100 Seiten Text | 5 ms | 10 ms |
| Haushaltsanhang | 22 ms | 69 ms |
| Zeitschrift, gescannt | 18 ms | 40 ms |
| `irs-p17-2023`, über 70.000 Objekte | 9 ms | 257 ms |

Das Neuschreiben geschieht im Hintergrund, das Fenster bleibt bedienbar. Die Suche nach Spuren macht davon höchstens ein Drittel aus.

### Vorher und nachher

„Vorher“ ist `main` (2b376da), beide Programme liefen abwechselnd. Start: je 9 Läufe nach einem verworfenen, Median (Spanne).

| | 100 Seiten Text vorher | nachher | `irs-p17-2023` vorher | nachher |
| --- | --- | --- | --- | --- |
| Erstes Bild, bereits scharf | 156 ms (153–163) | 156 ms (152–166) | 156 ms (155–159) | 156 ms (153–174) |
| Fenster sichtbar | 168 ms (166–175) | 169 ms (165–180) | 169 ms (167–172) | 168 ms (166–187) |
| Privater Speicher | 102 MB | 102 MB | 123 MB | 123 MB |

Drehen, bis neu gezeichnet ist, Median (längste) aus 12 Drehungen: 100 Seiten Text 5,8 ms (8,4) vorher und 5,5 ms (8,5) nachher, `irs-p17-2023` 13,3 ms (16,6) und 12,9 ms (16,0).

Bildrate: `--bench`, Median aus 6 Läufen (`irs-p17-2023`) und 3 Läufen (Text). „Arbeit“ ist die mittlere Rechenzeit des UI-Threads je Bild, hier mit Spanne, weil nebenbei auf dem Rechner gebaut wurde:

| | `irs-p17-2023`: Bilder/s vorher | nachher | Arbeit vorher | nachher | Text: Bilder/s vorher | nachher |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Scrollen, 1,5 px/pt | 237 | 238 | 0,19–0,28 ms | 0,19–0,28 ms | 241 | 241 |
| Zoomstufen | 232 | 232 | 0,19–0,32 ms | 0,19–0,30 ms | 239 | 237 |
| Scrollen, 2,93 px/pt | 237 | 236 | 0,21–0,31 ms | 0,21–0,30 ms | 240 | 240 |
| Schnelles Scrollen | 243 | 244 | 0,22–0,30 ms | 0,22–0,31 ms | 246 | 246 |
| Schnelle Zoomfolge | 234 | 234 | 0,20–0,29 ms | 0,20–0,30 ms | 238 | 238 |
| Privater Speicher am Ende | 438 MB | 438 MB | – | – | 401 MB | 401 MB |

Von allen Bildern der neuen Fassung kam eines zu spät (über 12,5 ms), von denen der alten keines.

## Geprüft

- **Testkorpus, nach Spuren gesucht:** Aus jeder der 23 mehrseitigen Dateien, die sich ändern lassen, wurden auf fünf Arten Seiten gelöscht: die erste, die mittlere, die letzte, jede zweite, alle bis auf eine. Danach wurde alles durchsucht, was in der neuen Datei steht, mit entpackten Datenblöcken: Wortfolgen, die es nur auf den gelöschten Seiten gab, und deren Inhalte und Bilder. Gefunden wurde nichts. Ausgenommen sind Titel und Metadaten des Dokuments, Schriften, Signaturen und das Standardskript von Adobe-Formularen. Die Prüfung liest den Text mit `blatt-text` und weiß nichts davon, was der Schreibcode entfernt.
- **Geschützte Dateien:** Seit Schritt 28 lassen sich auch sieben verschlüsselte Korpusdateien ändern. Dieselbe Suche findet auch dort nichts, also in 30 von 30 Dateien.
- **Testkorpus, Wege:** In denselben Dateien und mit umgekehrter Reihenfolge führen alle Links und Gliederungspunkte zur richtigen Seite, Seitennamen und Text stimmen, und die erste, mittlere und letzte Seite sehen pixelgenau aus wie vorher.
- **Gegenprobe:** Mit absichtlich falschen Seiten fallen alle 23 Dateien durch. Schaltet man das Entfernen für Gliederung, Formular, Struktur oder Namen einzeln ab, meldet die Prüfung das ebenfalls. Reste in Links und gemeinsamen Ressourcen kommen im Korpus nicht vor; dafür gibt es eigene Tests.
- **Mit dem PDF-Leser von Windows:** Die App hat in den 23 Dateien die erste Seite gelöscht und die zweite ans Ende verschoben. Windows zeigt alle mit richtiger Seitenzahl und Reihenfolge. In drei Dateien sehen sich die Seiten so ähnlich, dass eine Verwechslung mit der Nachbarseite nicht auffiele.
- **Verfälschte Dateien:** 24.000 kleine und 8.400 aus dem Korpus, jeweils auch mit einer gelöschten Seite. Nichts stürzt ab oder hängt.
- **Jedes Bild:** Der Pixeltest löscht, verschiebt und dreht jetzt auch, macht rückgängig und scrollt dabei, mit Treffern und ausgewähltem Text. In den drei Durchläufen waren 0 von 46.942 Bildern falsch. Hinweise wie „1 page deleted“ sind in diesem Test abgeschaltet.
- **Im Fenster, über Fensternachrichten und mit Kopien:** löschen und verschieben mit Tasten, Knöpfen und Kontextmenü; ziehen in einer Spalte und in mehreren, mit Mitscrollen und Abbruch; Auswahl mit Maus und Tastatur; „alle löschen“ wird abgelehnt; Entf im Suchfeld löscht keine Seite; zwei Seiten nebeneinander und einzeln geblättert; Suche mit Trefferliste, tote und lebende Links, Gliederung mit aufgerückten Unterpunkten, Vor und Zurück; speichern, erneut öffnen, nach dem Speichern rückgängig machen und wieder speichern (danach ist die Datei Byte für Byte die alte); Schließen mit verworfenen Änderungen und die Lesestelle danach. Dabei fiel ein Fehler auf, der behoben ist: Die Markierung des einzigen Treffers blieb stehen, wenn seine Seite gelöscht wurde.

Den Korpus prüft man so:

```powershell
cargo run --release -p blatt-pdf --example corpus -- delete corpus
```

Und mit Windows:

```powershell
$env:BLATT_CORPUS = "$PWD\corpus"; $env:BLATT_SAVED = "C:\temp\moved"; cargo test -p blatt-app pages_of_every -- --ignored --nocapture
```

```powershell
powershell -ExecutionPolicy Bypass -File tools\check-saved-with-windows.ps1 -Saved C:\temp\moved -Original corpus -Moved
```

## Bekannte Lücken

**Nicht geprüft**

- **Linux und macOS:** nichts davon wurde dort übersetzt oder ausprobiert. Auf dem Mac löscht auch die Rücktaste.
- **Andere PDF-Programme** als das von Windows. Windows zeigt außerdem nur Seiten; was Acrobat zu Formular, Gliederung und Struktur der neuen Dateien sagt, prüft Schritt 31.
- **Ein echter Screenreader,** Touch und Stift, das helle Aussehen der neuen Teile und Bildschirme mit anderer Skalierung.
- **Drucken durch den Dialog** nach dem Löschen. Ein Test druckt gelöschte und verschobene Seiten auf einen gedachten Drucker.

**Fehlt**

- **Reihenfolge für Screenreader:** Nach dem Verschieben liest die Struktur die Seiten noch in der alten Reihenfolge vor.
- **Text in Bildern und Schriften:** Eine eingebettete Schrift verrät, welche Buchstaben irgendwo vorkamen. Den Text selbst enthält sie nicht.
- **Zurückgeholte Seiten in Scans** sind für 0,2 bis 0,3 s weiß, bis sie gezeichnet sind.
- **Unbekannte Einträge:** Legt ein Programm Text gelöschter Seiten unter einem eigenen Namen ab, den kein Standard kennt, bleibt er stehen. Im Testkorpus kommt das nicht vor.
- **Beim Ziehen** lassen sich Seiten nicht in ein anderes Fenster oder in den Explorer legen.
