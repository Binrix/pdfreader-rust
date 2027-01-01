# Oberfläche: erste benutzbare Version

Stand: 22. Dezember 2026. `crates/blatt-app` ist jetzt ein Slint-Fenster, das PDF-Dateien öffnet, scrollt und zoomt.

```powershell
cargo run --release -p blatt-app -- datei.pdf
```

Kurzfassung: Das erste sichtbare Bild ist bereits scharf, im Median 423 ms nach dem Start (Spike: rund 385 ms). Seit der eigenen Kopie von FemtoVG sind es rund 250 ms, siehe [schneller-start.md](schneller-start.md). Scrollen läuft mit 120 Hz. Nach einem Zoomschritt in eine neue Stufe ist die Ansicht nach 26–67 ms scharf (Spike: 56 ms, Spanne 40–76). Lange Einzelbilder beim Nachschärfen sind von 28–44 ms auf 17–18 ms gesunken.

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Öffnen | Kommandozeile, Strg+O, Schaltfläche, Menü, Datei ins Fenster ziehen |
| Zuletzt geöffnete Datei öffnen | Klick in der Startansicht; dort Pfeil hoch/runter, Pos1/Ende wählen, Enter oder Leertaste öffnet; Menü „Open recent“ |
| Aus der Liste entfernen | Kreuz am Eintrag, Entf; alle mit „Clear list“ in Startansicht oder Menü |
| Scrollen | Mausrad, Scrollbalken, Pfeiltasten, Bild auf/ab, Leertaste (Umschalt: zurück), Pos1/Ende |
| Seite oder Paar wechseln | Pfeil links/rechts, solange die Seite in die Breite passt; beim Blättern auch alle Eingaben zum Scrollen, sobald die Seite zu Ende ist |
| Zwei Seiten nebeneinander | Strg+3, Schaltfläche, Menü „Two pages“; Titelseite allein: Menü „Cover page on its own“ |
| Blättern statt durchgehend scrollen | Strg+4, Menü „Page by page“ |
| Zu einer Seite springen | Strg+G oder ins Seitenfeld klicken, Zahl oder Seitenname („iv“), Enter; Esc bricht ab |
| Text auswählen | ziehen; Doppelklick Wort, Dreifachklick Zeile, Umschalt+Klick erweitert; Strg+A alles |
| Kopieren | Strg+C, Rechtsklick, Menü |
| Drucken (nur unter Windows) | Strg+P, Menü „Print…“; nur die aktuelle Seite: Menü „Print current page…“ |
| Link folgen | Klick; das Ziel einer Adresse steht unten links, Rechtsklick kopiert sie |
| Zurück und vor nach einem Sprung | Alt+Pfeil links, Alt+Pfeil rechts |
| Auswahl aufheben | Klick, Esc |
| Bearbeiten ein- und ausschalten | E, Schaltfläche, Menü „Edit“ |
| Seiten drehen, solange Bearbeiten an ist | R, Umschalt+R, Schaltflächen, Rechtsklick auf eine Miniatur |
| Seiten löschen, solange Bearbeiten an ist | Entf, Schaltfläche, Rechtsklick auf eine Miniatur |
| Seiten verschieben, solange Bearbeiten an ist | in den Miniaturen ziehen; Alt+Pfeil hoch/runter, Alt+Pos1/Ende, Schaltflächen, Rechtsklick |
| Text markieren, unterstreichen, durchstreichen, solange Bearbeiten an ist | H, U, S, Schaltflächen, Rechtsklick auf ausgewählten Text |
| Markierung umfärben, löschen | anklicken, dann 1 bis 4 oder Entf; M und Umschalt+M wählen die nächste und vorige |
| Notiz oder Kommentar lesen | anklicken; M und Umschalt+M gehen zur nächsten und vorigen |
| Notiz setzen, solange Bearbeiten an ist | N, Schaltfläche, Rechtsklick; dann auf die Seite klicken und schreiben, Esc ist fertig |
| Notiz ändern, verschieben, löschen | Doppelklick oder Enter; ziehen oder Pfeiltasten; Entf |
| Rückgängig, Wiederholen | Strg+Z, Strg+Y, Schaltflächen, Menü |
| Speichern, Speichern unter | Strg+S, Strg+Umschalt+S, Menü |
| Suchen | Strg+F, Schaltfläche, Menü; Esc im Suchfeld schließt, im Dokument erst nach der Auswahl |
| Nächster, vorheriger Treffer | F3 oder Enter im Suchfeld; mit Umschalt rückwärts |
| Alle Treffer auflisten | Strg+Umschalt+F, Schaltfläche in der Suchleiste, Reiter „Matches“ |
| Seitenleiste ein- und ausblenden | F4, Schaltfläche, Menü |
| In der Gliederung | Pfeil hoch/runter, Pos1/Ende wählen; Pfeil rechts/links klappt auf und zu; Enter oder Leertaste springt |
| In den Miniaturen | Pfeiltasten, Pos1/Ende; beim Bearbeiten für mehrere Seiten Strg+Klick, Umschalt+Klick, Umschalt+Pfeiltasten, Strg+Leertaste und Strg+A |
| In der Trefferliste | Pfeil hoch/runter, Bild auf/ab, Pos1/Ende wählen; Enter, Leertaste oder Klick springt |
| Breite der Seitenleiste | am Rand ziehen; dort angewählt Pfeil links/rechts |
| Zoomen | Strg+Rad am Mauszeiger, Strg+Plus/Minus, Schaltflächen; feste Stufen von 10 bis 1600 % |
| Tatsächliche Größe | Strg+0 oder Klick auf die Prozentzahl |
| Ganze Seite, Seitenbreite | Strg+1, Strg+2 |
| Über Blatt | Menü (oberste Ebene), enthält das unveränderte `AboutSlint` |

Bei „Ganze Seite“ blättern Bild auf/ab und Leertaste seitenweise. „Ganze Seite“ und „Seitenbreite“ gelten für das Paar, wenn zwei Seiten nebeneinander stehen. Die Anordnungen beschreibt [seitenanordnung.md](seitenanordnung.md). Suche und Seitenleiste beschreibt [suche-seitenleiste.md](suche-seitenleiste.md), die Trefferliste [trefferliste.md](trefferliste.md), das Auswählen und Kopieren [textauswahl.md](textauswahl.md), Links [links.md](links.md), das Drucken [drucken.md](drucken.md), das Bearbeiten und Speichern [drehen-speichern.md](drehen-speichern.md), [seiten-loeschen.md](seiten-loeschen.md) und [text-markieren.md](text-markieren.md).

Verbietet eine PDF das Kopieren oder das Drucken, tut Blatt es nicht und sagt, warum, siehe [textauswahl.md](textauswahl.md#kopierverbot). Braucht eine Datei ein Passwort, fragt Blatt danach, siehe [passwort.md](passwort.md).

100 % heißt tatsächliche Größe: ein PDF-Punkt sind 96/72 logische Pixel. In den Spikes war 100 % ein Pixel pro Punkt. Deren „150 %“ sind hier 113 %, deren „293 %“ sind 220 %.

Fenstergröße, Maximierung, Skalierung, Zoom, Anordnung und die Farben zum Markieren stehen in `%APPDATA%\Blatt\settings.txt`, eine Zeile je Wert. Unlesbare Werte werden einzeln durch Vorgaben ersetzt.

## Aufbau

| Modul | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `main` | Startreihenfolge | ja |
| `app` | verbindet Fenster, `blatt-view` und Render-Threads | ja |
| `document` | Datei lesen und öffnen, Render-Threads, Fehlermeldungen | nein |
| `backlog` | verteilt neue Kacheln auf mehrere Bilder | nein |
| `pixels` | Pixelpuffer, in den die Render-Threads schreiben und aus dem Slint zeichnet | ja |
| `tiles` | gleicht die Kacheln im Fenster mit dem Kern ab | ja |
| `scroll`, `zoom`, `keys`, `settings` | Rechnen und Übersetzen, ohne Fenster testbar | nein |
| `app/arrange`, `page_turns` | Anordnung wechseln, wann das Mausrad blättert, siehe [seitenanordnung.md](seitenanordnung.md) | nur `app/arrange` |
| `printing`, `app/print` | Druckauftrag auf eigenem Thread, Fortschritt und Meldungen, nur unter Windows, siehe [drucken.md](drucken.md) | nur Fenster |
| `bench` | Messungen, nur mit Feature `bench` | ja |
| `openings`, `app/password` | welche Datei gerade öffnet und welche auf ihr Passwort wartet, siehe [passwort.md](passwort.md) | nur `app/password` |
| `edits`, `versions`, `turns`, `page_set`, `saving`, `app/edit`, `app/save` | Seiten ändern, rückgängig machen und speichern, siehe [drehen-speichern.md](drehen-speichern.md) | nur `app/edit` und `app/save` |
| `page_map`, `app/pages` | welche Seite im Fenster welche der Datei ist; Seiten auswählen, löschen, verschieben, siehe [seiten-loeschen.md](seiten-loeschen.md) | nein |
| `spot`, `recent`, `history` | Stelle im Dokument, Liste der zuletzt geöffneten Dateien, Lesen und Schreiben im Hintergrund, siehe [zuletzt-geoeffnet.md](zuletzt-geoeffnet.md) | nein |
| `ui/*.slint` | Aussehen, Namen und Rollen für Hilfstechnik | – |

- **Start**: Das Dokument wird mit der gespeicherten Geometrie geplant, bevor das Fenster entsteht. Slint zeichnet das erste Bild noch in das verborgene Fenster. Bis dahin sind die Kacheln fertig.
- **Threads**: Der UI-Thread liest und rendert nichts. Es laufen ein Viertel so viele Render-Threads wie logische Kerne, mindestens 2 und höchstens 4, hier 3. Sie teilen sich das geöffnete Dokument (`HayroDoc::share`), rendern mit `with_raster_threads_by_priority(4, 2)` und haben je einen eigenen Speicher für Schriften.
- **Pixel:** Die Render-Threads schneiden ihre Kacheln selbst zu und schreiben dabei gleich in Slints Puffer. Der UI-Thread kopiert keine Pixel mehr, er reicht nur Verweise weiter.
- **Bilder und Positionen** liegen in getrennten Modellen. Slint lädt eine Textur neu hoch, sobald das Bild eines Elements gesetzt wird. So kostet Verschieben nichts.
- **Absturz in hayro**: Ein Render-Thread öffnet sein Dokument neu, die übrigen Seiten bleiben benutzbar.
- **Suche und Seitenleiste** kamen in Schritt 7 dazu, siehe [suche-seitenleiste.md](suche-seitenleiste.md).

`blatt-view` blieb unverändert. `blatt-render-hayro` unterscheidet neu `PasswordRequired` und `UnsupportedEncryption` von defekten Dateien.

## Neue Abhängigkeiten

| Crate | Grund | Geprüft |
| --- | --- | --- |
| `slint`, `slint-build` 1.19.1 | Oberfläche | nur FemtoVG und Software-Renderer; keine Skia-Bindings im Abhängigkeitsbaum |
| `rfd` 0.18.0 | Meldungen des Systems, außerhalb von Windows auch der Dateidialog | MIT; nutzt unter Windows nur Crates, die Slint schon mitbringt |
| `windows`, `windows-core` 0.62.2 | Dateidialoge unter Windows, siehe [unten](#dateidialog), [Drucken](drucken.md) und Zugriffsrechte beim [Speichern](drehen-speichern.md) | MIT/Apache; dieselben Versionen, die Slint schon mitbringt |
| `memory-stats` 1.2.0 | Speichermessung | nur mit Feature `bench` |

`tiny-skia` im Baum ist eine reine Rust-Bibliothek und kam mit Slints SVG-Unterstützung; mit Skia hat sie nur den Namen gemeinsam. Die Versionen von hayro und vello_cpu sind gleich geblieben. `blatt-app` braucht wegen Slint Rust 1.95, die übrigen Crates bleiben bei 1.92.

Slint 1.19 meldet unter Windows keine abgelegten Dateien. Das übernimmt winit über das Feature `unstable-winit-030`, das von Semver ausgenommen ist. Deshalb ist die Slint-Version exakt festgelegt.

## Dateidialog

Auf dem Entwicklungsrechner verschwindet der Windows-Dialog nach „Öffnen“ oder „Abbrechen“ sofort, kehrt aber erst nach 5,1 Sekunden zum Programm zurück. Das trifft jedes Programm, auch den Dialog von .NET in PowerShell. In den Dialog klinken sich dort Google Drive und Dropbox ein; ob eines davon der Grund ist, ist nicht nachgewiesen. `rfd` wartet auf die Rückkehr, deshalb erschien ein so geöffnetes Dokument erst nach 5,2 Sekunden.

`blatt-dialog` lässt sich die Datei stattdessen schon beim Klick auf „Öffnen“ melden (`IFileDialogEvents::OnFileOk`). Den Rest wartet ein eigener Thread ab, und nach „Abbrechen“ lässt sich gleich ein neuer Dialog öffnen. Ein Dokument steht so 48 bis 77 ms nach dem Klick im Fenster (drei Dateien, Release-Build). Dafür ist `unsafe` nötig. Es bleibt im Workspace verboten, außer hier, in `blatt-print`, in `blatt-save` und im Pixeltest.

Seit Schritt 22 fragt dieselbe Crate auch, wohin gespeichert werden soll. Gibt es die Datei schon, fragt Windows nach, und erst danach erfährt Blatt den Namen.

Vier Tests bedienen echte Dialoge und laufen deshalb nur auf Anforderung:

```powershell
cargo test -p blatt-dialog -- --ignored
```

Außerhalb von Windows zeigt weiterhin `rfd` den Dialog. Dieser Weg wurde hier nur übersetzt, nicht ausprobiert.

## Messwerte

Ryzen 5 2600X, RX 580, 2560×1440 bei 120 Hz, 125 % Skalierung, Fenster 1250×1125 Pixel, Release-Build, Rechner unter 1 % Last. Dateien und Ablauf wie in [spike-gui-3.md](spike-gui-3.md).

```powershell
cargo run --release -p blatt-app --features bench -- --startup target/spike/synthetic/text-100.pdf
```

```powershell
cargo run --release -p blatt-app --features bench -- --bench target/spike/synthetic/text-100.pdf
```

### Start

Diese Werte sind überholt: Heute startet Blatt rund 165 ms schneller, siehe [schneller-start.md](schneller-start.md).

Je 7 Läufe nach einem verworfenen, Median, gemessen ab `main`.

| | Spike, text-100 | text-100 | vector-30 |
| --- | --- | --- | --- |
| Erstes Bild gezeichnet und scharf | 383–385 ms | 423 ms | 440 ms |
| Fenster sichtbar | 429 ms | 461 ms | 479 ms |
| Arbeitsspeicher / privat | 123 / 132 MB | 106 / 120 MB | 115 / 132 MB |

Der Start ist rund 35–40 ms langsamer als im Spike. Vermutlich liegt das an der größeren Oberfläche mit Schrift, Symbolen und Menü; aufgeschlüsselt ist es nicht. Der jeweils erste Lauf nach dem Bauen brauchte 700–760 ms. Ein echter Kaltstart nach dem Hochfahren ist nicht gemessen.

**Korrektur:** Bei diesen Messungen war das erste Bild noch falsch zusammengesetzt, siehe [Falsche Einzelbilder](#falsche-einzelbilder). Scharf und richtig war erst das zweite. Seit der Korrektur stimmt schon das erste; die Startzeit blieb im direkten Vergleich gleich (Median 450 ms vorher, 446 ms nachher; maximiertes Fenster, ohne LTO). Der Arbeitsspeicher nach dem Start ist dabei von 108 auf 132 MB gestiegen, weil die Kacheln jetzt schon im ersten Bild stecken. Die Speicherwerte in der Tabelle sind also zu niedrig.

### Bildrate

Diese Werte stammen aus der ersten Fassung, die heutigen stehen in [zoomen-speicher.md](zoomen-speicher.md).

Ein Bild gilt als verpasst, wenn es länger als 12,5 ms braucht.

| Phase | Spike | text-100 | vector-30 |
| --- | --- | --- | --- |
| Scrollen, 1,5 px/pt | 120,1 fps, 0 % | 120,0 fps, 0,0 % | 119,8 fps, 0,2 % |
| Zoomstufen im Sekundentakt | 118,5 fps, 1,6 % | 119,2 fps, 0,8 % | 118,9 fps, 1,2 % |
| Scrollen, 2,93 px/pt | 119,4 fps, 0,4 % | 119,7 fps, 1,2 % | 119,7 fps, 0,4 % |
| Schnelles Scrollen | nicht verglichen | 119,2 fps, 0,7 % | 117,6 fps, 2,0 % |
| Schnelle Zoomfolge | 117,0 fps, 3,1 % | 119,0 fps, 1,6 % | 118,4 fps, 1,4 % |

Weiße Flächen gab es bei keinem Zoomschritt. Am Ende des Ablaufs belegt der Prozess 380–420 MB, davon bis zu 256 MB Kachel-Cache. Im maximierten Fenster (Ansicht 2560×1284, ein Lauf) blieb es bei 118–120 fps, 478 ms bis zum ersten Bild und 409 MB.

### Texturen pro Bild

**Überholt:** Seit die Render-Threads zuschneiden, sind es zwei Render-Kacheln je Bild, siehe [zoomen-speicher.md](zoomen-speicher.md#hochlade-grenze). Dort stehen auch die heutigen Werte.

Ohne Begrenzung fielen beim Nachschärfen bis zu 36 Texturen in ein Bild. Jetzt nimmt der Kern pro Bild höchstens eine volle Render-Kachel (1024×1024 Pixel, 16 Texturen) an neuen sichtbaren Kacheln an, bis dahin zeigt er die Ersatzkacheln weiter. Das erste Bild eines Dokuments ist ausgenommen.

text-100, je drei Läufe:

| | vorher | nachher |
| --- | --- | --- |
| Längstes Bild, Zoomstufen | 28–44 ms | 17–18 ms |
| Längstes Bild, schnelle Zoomfolge | 28–34 ms | 16–19 ms |
| Scharf nach Zoom in eine neue Stufe | 25–53 ms | 26–62 ms |
| Längstes Bild, Zoom beim schnellen Scrollen | 25–27 ms | 21–29 ms |

Die Begrenzung kostet also bis zu rund 30 ms beim Schärfen, die Bildmitte ist dabei meist zuerst fertig. Bei vector-30 war der Unterschied kleiner (längstes Bild 25 statt 17 ms, je ein Lauf).

Nicht begrenzt sind Kacheln, die schon im Cache liegen: Beim Zurückzoomen kommen sie auf einmal ins Bild. Daher stammt vermutlich der unveränderte Wert in der letzten Zeile.

### Falsche Einzelbilder

Beim Scrollen sprang das Bild kurz, und für einen Moment war ein schwarzer Kasten zu sehen. Ursache: Die Ansicht wurde in `RenderingState::BeforeRendering` geändert. Slint gleicht seine Elemente aber schon davor mit den Modellen ab. Neue Positionen wirkten deshalb sofort, neue und entfernte Kacheln und Seiten erst ein Bild später. Jetzt bereitet `blatt-app` jedes Bild bei `RedrawRequested` vor, das allererste bei `RenderingSetup`.

Geprüft mit einem Wegwerfprogramm, das jedes gezeichnete Bild aus der GPU liest und mit den Kacheln des Viewer-Kerns vergleicht:

| | vorher | nachher |
| --- | --- | --- |
| Falsche Bilder beim Scrollen | 181 von 1830 | 0 von 5207 |
| Falsche Bilder beim Scrollen und Zoomen | nicht gemessen | 0 von 918 |

Die Messungen mit `--bench` zeigen solche Fehler nicht: Sie prüfen, was der Viewer-Kern liefert, nicht die Pixel auf dem Bildschirm. Das übernimmt inzwischen ein eigener Test, siehe [suche-seitenleiste.md](suche-seitenleiste.md#pixeltest).

## Geprüft

Die gebaute App wurde gestartet und über Fensternachrichten und UI Automation bedient; die Ergebnisse wurden an Bildschirmfotos und an der Zugänglichkeitsstruktur abgelesen.

- Alle Tasten und Schaltflächen oben, Mausrad, Strg+Rad, Ziehen des Scrollbalkens, Seitensprung (auch 999), Tab-Reihenfolge, Über-Dialog mit Tastatur, Dateidialog mit Abbruch und Auswahl, zweites Dokument
- Alle 100 Dateien des Testkorpus: kein Absturz. Fünf werden mit Meldung abgelehnt, darunter die passwortgeschützte. Nach deren Passwort fragt Blatt inzwischen, siehe [passwort.md](passwort.md).
- Fehlende, leere und zufällige Dateien, Textdatei, Ordner, Umlaute und Leerzeichen im Namen, kaputte Einstellungsdatei
- Hell und dunkel, Software-Renderer über `SLINT_BACKEND=winit-software`
- Ablegen von Dateien: In einem Wegwerfprogramm mit denselben Modulen wurde das Drop-Ziel des Fensters mit einem echten Explorer-Datenobjekt aufgerufen. Hinweis, Abbruch und Öffnen funktionieren.

## Bekannte Lücken

**Nicht geprüft**

- Drag & Drop mit der Maus aus dem Explorer, ein echtes Touchpad, ein echter Screenreader
- Wechsel zwischen Bildschirmen mit verschiedener Skalierung
- Linux und macOS
- Rechner ohne OpenGL; nur der erzwungene Software-Renderer lief. Dort zeigte das Bildschirmfoto unten einen etwa 10 Pixel hohen hellen Streifen, dessen Ursache offen ist.

**Fehlt**

- Seiteninhalt für Screenreader; vorgelesen werden Bedienelemente und Seitenzahl.
- Fensterposition wird nicht gespeichert.
- Wischgesten auf Touchscreens, eigenes Programmsymbol
- Hinweis, wenn sich eine einzelne Seite nicht darstellen lässt; sie bleibt weiß.

**Aufgefallen**

- `derived-p17-truncated.pdf` öffnet mit 3120 Seiten, das unbeschädigte Original hat 142. Das entsteht bei der Reparatur in hayro.
- `pdfjs-encrypted-attachment.pdf`, `qpdf-issue-101.pdf`, `qpdf-issue-146.pdf` und `derived-tracemonkey-truncated.pdf` lehnt hayro als beschädigt ab.
- `pdfjs-xfa_filled_imm1344e.pdf` brauchte zweimal über eine Sekunde bis zum Öffnen, später 0,46 s. Der Prozess rechnete währenddessen nicht; die Ursache ist offen.
- Ein Release-Build dauert wegen `lto = "fat"` nach jeder Änderung rund vier Minuten.
