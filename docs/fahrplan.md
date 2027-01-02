# Fahrplan

Stand: 1. Januar 2027. Renderer ist hayro, Oberfläche ist Slint. PDFium bleibt nur zum Vergleich im Workspace und wird nicht ausgeliefert.

Jeder Schritt bekommt eine eigene Sitzung auf einem eigenen Branch. Die Spalte „wartet auf“ zeigt, was vorher fertig sein muss.

## Erledigt

| # | Schritt | Ergebnis |
|---|---|---|
| 1 | Darstellungstreue | Bei hayro bleiben. Echte Dokumente unterscheiden sich nur in der Kantenglättung. 100 Test-PDFs über `tools/fetch-corpus.ps1`. [spike-treue.md](spike-treue.md) |
| 2 | Slint-Lizenz | Kein Hindernis. Slint unter der gebührenfreien Lizenz 2.0, der Kern bleibt MIT/Apache. Pflicht: `AboutSlint` in einem Über-Dialog. [lizenz-slint.md](lizenz-slint.md) |
| 3 | Start und Nachschärfen | Erste Seite scharf nach 0,27 s (Skia) oder 0,40 s (FemtoVG), nach dem Zoom scharf nach 56 statt 77 ms. [spike-gui-3.md](spike-gui-3.md) |
| 4 | Viewer-Kern | Crate `blatt-view`. [viewer-kern.md](viewer-kern.md) |
| 5 | Text und Gliederung | Crate `blatt-text`. [spike-text.md](spike-text.md) |
| 9 | Viewer-Kern angepasst | Planen vor dem Fenster, grobe Seitenstufe, Raster-Threads pro Aufruf. [viewer-kern.md](viewer-kern.md) |
| 6 | Oberfläche | `blatt-app` öffnet, scrollt und zoomt PDFs in einem Slint-Fenster. Erste Seite scharf nach 0,42 s, Scrollen mit 120 Hz. [oberflaeche.md](oberflaeche.md) |
| 7 | Suche, Miniaturen, Gliederungsleiste | Suche mit erstem Treffer nach etwa 10 ms, Seitenleiste mit Gliederung und Miniaturen, Pixeltest für jedes gezeichnete Bild. Start und Bildrate unverändert. [suche-seitenleiste.md](suche-seitenleiste.md) |
| 10 | Text auswählen und kopieren | Mit Maus und Tastatur, auch über Seiten hinweg. 120 Bilder/s, auch wenn 1.298 Seiten ausgewählt sind; sie zu kopieren dauert rund 1 s. [textauswahl.md](textauswahl.md) |
| 11 | Dateidialog | Ein im Dialog gewähltes Dokument erscheint unter Windows nach unter 0,1 statt gut 5 s, über die eigene Crate `blatt-dialog`. [oberflaeche.md](oberflaeche.md#dateidialog) |
| 12 | Links | Klick springt im Dokument oder öffnet Web- und Mailadressen, deren Ziel vorher zu sehen ist; Alt+Pfeil links geht zurück. Start und Bildrate unverändert. [links.md](links.md) |
| 13 | Zuletzt geöffnete Dateien | Liste in Startansicht und Menü; jedes Dokument öffnet an der alten Stelle, schon im ersten Bild. Von Anfang an eingeschaltet, abschaltbar in `settings.txt`. [zuletzt-geoeffnet.md](zuletzt-geoeffnet.md) |
| 14 | Trefferliste | Dritter Reiter der Seitenleiste mit Text und Seite zu jedem Treffer. 120 Bilder/s auch bei 684.633 Treffern, Start und Suche unverändert. [trefferliste.md](trefferliste.md) |
| 15 | Einzel- und Doppelseite | Zwei Seiten nebeneinander, auf Wunsch mit einzelner Titelseite, und Blättern statt Scrollen. Umgeblätterte Seiten sind in Textdokumenten nach höchstens 11 ms scharf, die bisherige Ansicht ist so schnell wie vorher. [seitenanordnung.md](seitenanordnung.md) |
| 16 | Drucken | Strg+P mit dem Druckdialog von Windows, über die eigene Crate `blatt-print`. Jede Seite passend auf dem Papier, rund 0,35 bis 0,6 s je Seite bei 600 dpi, Fortschritt und Abbrechen im Fenster. Auf Papier sind drei Testseiten geprüft, der Rest nur nach PDF; Linux und macOS fehlen. Start und Bildrate unverändert. [drucken.md](drucken.md) |
| 17 | Lizenzliste | „Licenses“ im Über-Dialog zeigt alle fremden Pakete, Schriften und Tabellen im Programm mit ihren Lizenztexten. `cargo run -p licenses` schreibt die Listen für Windows, Linux und macOS, ein Test hält sie aktuell. Aus den Spikes ist nichts im Programm übrig. Start unverändert. [lizenzen.md](lizenzen.md) |
| 18 | Druck- und Kopierverbote | Verbietet eine PDF das Drucken oder Kopieren, tut Blatt es nicht und sagt, warum. Lesen, Suchen und Auswählen bleiben erlaubt. Geprüft wird erst beim Drucken oder Kopieren, meist in Mikrosekunden. [textauswahl.md](textauswahl.md#kopierverbot) |
| 19 | Passwortabfrage | Geschützte PDFs öffnen mit ihrem Passwort, auf jedem Weg und auch beim Start. Das Passwort des Eigentümers hebt Druck- und Kopierverbote auf. Gespeichert wird es nirgends. Start unverändert. [passwort.md](passwort.md) |
| 20 | Pipeline | GitHub baut Blatt nach jedem Push für Windows, Linux und macOS, startet es zur Probe, lässt die Tests laufen und legt die Programme zum Herunterladen bereit. Für den Mac ist es eine App für beide Prozessoren. [pipeline.md](pipeline.md) |
| 21 | PDFs schreiben | `blatt-pdf` hängt Änderungen an oder schreibt die Datei neu, noch ohne Oberfläche: Seiten drehen, umsortieren, weglassen, Text markieren. Anhängen dauert mit erneutem Öffnen im Median 0,03 ms, bei 1.298 Seiten 11 ms. Von 100 Testdateien lassen sich 83 ergänzen und 87 neu schreiben, pixelgleich und zusammen etwas kleiner als vorher. Verschlüsselte kamen mit Schritt 28 dazu. [pdf-schreiben.md](pdf-schreiben.md) |
| 22 | Drehen, rückgängig, speichern | Seiten drehen, einzeln oder mehrere auf einmal, mit Strg+Z auch über das Speichern hinweg. Eine gedrehte Textseite steht nach 4 ms da und ist nach 9 bis 21 ms neu gezeichnet. Strg+S dauert bei 18 MB 18 ms und lässt das Original bei jedem Abbruch heil. Vor ungespeicherten, signierten und beschädigten Dateien fragt Blatt. 87 der 100 Testdateien lassen sich drehen und speichern. Start und Bildrate unverändert. [drehen-speichern.md](drehen-speichern.md) |
| 23 | Seiten löschen und verschieben | In den Miniaturen mit Ziehen, Tasten und Mehrfachauswahl, rückgängig auch nach dem Speichern. Nach 1 bis 3 ms steht alles scharf da. Suche, Links, Gliederung, Seitennamen und Lesestelle gehen mit. Beim Speichern verschwindet auch, was Formular, Gliederung und Struktur über gelöschte Seiten sagen; in 23 von 23 mehrseitigen Testdateien bleibt nichts zurück. Start, Bildrate und Drehen unverändert. [seiten-loeschen.md](seiten-loeschen.md) |
| 24 | Text markieren | Textmarker, Unterstreichen und Durchstreichen in vier Farben, mit Maus und Tastatur. Anklicken, umfärben und löschen geht auch bei Markierungen aus anderen Programmen. Die Markierung steht im nächsten Bild und ist in Textdokumenten nach 16 bis 29 ms neu gezeichnet. Eine gelöschte verschwindet samt Kommentar aus der Datei. 94 der 100 Testdateien kommen durch Markieren, Umfärben und Löschen. Start, Bildrate, Textauswahl und Drehen unverändert. [text-markieren.md](text-markieren.md) |
| 25 | Notizen | Notizen setzen, ändern, verschieben, umfärben und löschen, mit Maus und Tastatur. Notizen und Kommentare aus anderen Programmen zeigt Blatt mit Antworten und Verfassern, auch ohne „Bearbeiten“ und auch, wenn sie kein eigenes Bild haben. Eine neue Notiz steht im nächsten Bild und ist in Textdokumenten nach 12 bis 22 ms neu gezeichnet. Geänderter Text verschwindet aus der Datei wie gelöschter. 94 der 100 Testdateien kommen durch alle Schritte. Start, Bildrate und die übrigen Werkzeuge unverändert. [notizen.md](notizen.md) |
| 27 | Formulare ausfüllen | Textfelder, Kästchen, Optionsfelder und Auswahllisten, mit Maus und Tab, auch ohne „Bearbeiten“. Ein Buchstabe steht nach rund 3 ms da, an derselben Stelle wie später in der Datei, und jeder Leser zeigt ihn. Alte Werte verschwinden aus der Datei, auch der XFA-Teil und das Siegel von Adobe. Alle sieben ausfüllbaren Formulare des Testkorpus kommen durch, und der PDF-Leser von Windows zeigt sie genauso. Skripte führt Blatt nicht aus. Start, Bildrate und die übrigen Werkzeuge unverändert. Mit Acrobat noch nicht geprüft. [formulare.md](formulare.md) |
| 28 | Verschlüsselte Dateien speichern | Geschützte Dateien lassen sich ändern und bleiben geschützt, mit denselben Passwörtern und Verboten, für RC4, AES-128 und AES-256. Alle Verfahren kommen aus RustCrypto, auch die der Passwortabfrage. .NET und der PDF-Leser von Windows bestätigen das Ergebnis. Passt der Schlüssel nicht zur Datei, speichert Blatt nicht. Unverschlüsselte Dateien ergeben dieselben Bytes, Start unverändert. [verschluesselt-speichern.md](verschluesselt-speichern.md) |

### Code-Bewertung

Nach Schritt 7 wurde der Code in drei Sitzungen bewertet: Viewer-Kern, Renderer und Suche, Lesbarkeit. Alle empfohlenen Vorschläge sind umgesetzt, in acht Paketen. Die Werte sind Mediane auf dem Entwicklungsrechner.

| Paket | Ergebnis |
|---|---|
| 1 Fehler und Grundlagen | Kleine Fehler behoben, Rust-Version, Formatierung und Lizenztexte festgelegt |
| 2 Suchtext behalten | In 5.000 Seiten ist jede weitere Suche nach etwa 25 ms fertig. [suche-seitenleiste.md](suche-seitenleiste.md) |
| 3 Schneller Start | Erste Seite scharf nach 251 statt 419 ms. [schneller-start.md](schneller-start.md) |
| 4 Zoomen und Speicher | Nach 48 Zoomschritten scharf nach 23 statt 132 ms, 525 statt 1.266 MB. [zoomen-speicher.md](zoomen-speicher.md) |
| 5 Viele Suchtreffer | 120 statt 90 bis 98 Bilder/s bei tausenden Treffern. [suche-seitenleiste.md](suche-seitenleiste.md) |
| 6 Dunkle Seiten | Keine helle Linie mehr am rechten und unteren Rand. [seitenrand.md](seitenrand.md) |
| 7 Bildlastige Seiten | JPEG-2000-Seite nach dem Zoomen scharf nach 226 statt 507 ms. [bildseiten.md](bildseiten.md) |
| 8 Aufräumen | `app.rs` aufgeteilt, gemeinsame Test-Werkzeuge in `blatt-testkit`, Suche über weiche Trennstriche am Zeilenende |

Zurückgestellt sind weitere Lints und eine erweiterbare Plugin-API (vor API 1.0). Das Zusammenlegen von `History` und Zustand in `blatt-doc` kam mit Schritt 22.

## Entschieden: FemtoVG als Slint-Renderer

`blatt-app` nutzt FemtoVG. Skia zeigte die erste Seite im Vergleich zwar gut 0,1 s früher, lädt beim Build aber vorkompilierte Bibliotheken von GitHub, und das ist nicht gewünscht. `require_opengl()` wird nicht gesetzt: Es spart nur rund 30 ms, und ohne OpenGL würde Slint dann nicht mehr auf den Software-Renderer ausweichen. Seit der eigenen Kopie von FemtoVG ist die erste Seite nach etwa 0,25 s scharf, siehe [schneller-start.md](schneller-start.md).

## Viewer 0.1

Ziel ist, dass das Lesen vollständig funktioniert und die Zielwerte erreicht.

Alle geplanten Schritte sind erledigt, und der Kernumfang „Lesen“ aus dem [Konzept](konzept.html) ist unter Windows vollständig. Offen ist noch:

- Auf Papier drucken: über den Dialog, beidseitig, mehrere Kopien, siehe [drucken.md](drucken.md#bekannte-lücken).
- Linux und macOS: Blatt baut und startet dort, und die Tests bestehen. Bedient hat es noch niemand, und das Drucken fehlt, siehe [pipeline.md](pipeline.md).

## Bearbeiten 0.2

Der Plan steht in [bearbeiten.md](bearbeiten.md), mit einem Versuch an den 100 Testdateien. Die Schritte 21 bis 25, 27 und 28 sind erledigt. PDFs schreibt eigener Code auf hayro-syntax statt lopdf, die Kryptografie kommt aus fertigen Bibliotheken (RustCrypto). Gelöschtes verschwindet beim Speichern wirklich aus der Datei. Der Änderungsverlauf kommt erst nach 0.2.

| # | Schritt | wartet auf |
|---|---|---|
| 26 | Freihand | – |
| 29 | Seiten aus einer anderen PDF einfügen | – |
| 30 | Nach einem Absturz wiederherstellen | – |
| 31 | Abschluss mit Code-Bewertung und „Bereinigt speichern“ | alle |

## Später und nebenbei

- **Code-Bewertung:** Nach jedem Schritt wiederholen, der tempokritischen Code ändert, mit höherem Denkaufwand. Tempo-Vorschläge werden mit Messungen belegt, umgesetzt wird erst nach Auswahl.
- **Entpackte Bilder behalten:** Nach jedem Zoomschritt entpackt hayro ein großes Bild noch einmal. Das zu sparen, geht nur in hayro selbst, als Beitrag oder eigene Kopie, siehe [bildseiten.md](bildseiten.md). Noch nicht entschieden.
- **Oberfläche:** Es fehlen Programmsymbol und ein Hinweis bei nicht darstellbaren Seiten. Bei Dateien, die sich ohne Passwort öffnen, aber etwas verbieten, lässt sich das Passwort des Eigentümers noch nicht nachreichen, siehe [passwort.md](passwort.md#bekannte-lücken). Von Hand zu prüfen sind der Dateidialog unter Linux und macOS, Drag & Drop aus dem Explorer, Touchpad, Screenreader und Bildschirme mit verschiedener Skalierung. Siehe [oberflaeche.md](oberflaeche.md).
- **Systemschriften** (Schritt 8, zurückgestellt): Ein `font_resolver` für `blatt-render-hayro`. Nicht eingebettete CJK-Schriften werden bis dahin nicht gezeichnet, für Arial oder Times New Roman nimmt hayro eingebaute Ersatzschriften. Im selben Schritt: Text durchsuchbar machen, dessen Schrift nur Glyphennummern nennt (`g138`), indem die installierte Originalschrift die Buchstaben liefert und die Zeichenbreiten die Zuordnung bestätigen. Mit Cambria und `pdfjs-TAMReview` passten im Versuch alle 80 Zeichen, siehe [suche-seitenleiste.md](suche-seitenleiste.md). Denkaufwand: high.
- **Leserichtung von rechts nach links:** In japanischen oder arabischen Büchern stehen die Seiten eines Paars vertauscht, weil Blatt die Angabe in der PDF nicht auswertet. So entschieden am 28. Dezember 2026, Einzelheiten in [seitenanordnung.md](seitenanordnung.md).
- **hayro:** Drei Fehler sind upstream noch nicht gemeldet: Eine AES-256-Datei, bei der nur die Anhänge verschlüsselt sind, öffnet nicht. Eine abgeschnittene Datei bekommt nach der Reparatur 3.120 statt höchstens 142 Seiten. Muss eine Datei repariert werden, die ein Passwort braucht, meldet hayro sie als ungültig statt nach dem Passwort zu fragen. Transparenzgruppen zeichnet seit dem 1. Januar 2027 eine eigene Kopie von hayro, damit Textmarker aus anderen Programmen den Text nicht mehr verdecken. Offen bleiben Knockout-Gruppen und nicht isolierte Gruppen mit Deckkraft, Maske oder eigener Mischung, siehe [vendor/README.md](../vendor/README.md#hayro). Der Vergleich ist zu wiederholen, sobald PR #1395 (Transparenzgruppen) und Issue #1585 (Kontur mit Alpha) erledigt sind; dann kann auch die Kopie weg.
- **Lizenzen unter Linux:** Vor einer Weitergabe ist zu klären, was die Plasma-Protokolle unter LGPL verlangen, siehe [lizenzen.md](lizenzen.md#offen).
- **Slint:** Drei Detailfragen zur Lizenz stehen in [lizenz-slint.md](lizenz-slint.md). Die Frage zu Plugin-Panels muss geklärt sein, bevor die Plugin-API festgeschrieben wird.
- **Text:** Suche in Arabisch und Hebräisch, Lesereihenfolge bei Tabellen, siehe [spike-text.md](spike-text.md). Beim Kopieren offen: Am Zeilenende getrennte Wörter bleiben getrennt, und „Alles auswählen“ nimmt auch unsichtbaren Text mit, siehe [textauswahl.md](textauswahl.md).
