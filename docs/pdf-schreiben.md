# PDFs schreiben

Stand: 1. Januar 2027 · Schritt 21 aus dem [Fahrplan](fahrplan.md), geplant in [bearbeiten.md](bearbeiten.md), ergänzt in den Schritten 23 bis 25 und 27. Verschlüsselte Dateien kamen mit [Schritt 28](verschluesselt-speichern.md) dazu

`blatt-pdf` schreibt geänderte PDFs: Seiten drehen, umsortieren und weglassen, Text markieren, Notizen setzen, vorhandene Markierungen und Notizen ändern und löschen, Formulare ausfüllen. Die App benutzt alles davon, siehe [drehen-speichern.md](drehen-speichern.md), [seiten-loeschen.md](seiten-loeschen.md), [text-markieren.md](text-markieren.md), [notizen.md](notizen.md) und [formulare.md](formulare.md).

Kurzfassung: Es gibt zwei Wege. Anhängen lässt das Original Byte für Byte stehen und dauert mit dem erneuten Öffnen meist unter 0,1 ms, bei 1.298 Seiten 11 ms. Neu schreiben behält nur, was noch gebraucht wird, und repariert dabei beschädigte Dateien. Von den 100 Testdateien lassen sich 90 ergänzen und 94 neu schreiben, und die Seiten sehen danach aus wie vorher. Neu geschrieben ist keine mehr als 0,3 % größer als das Original, zusammen sind sie kleiner. Der PDF-Leser von Windows bestätigt das.

## Benutzen

```rust
let file = PdfFile::new(bytes).with_password(password);
let original = Original::open(&file)?;
let mut changes = Changes::none(original.page_count());
changes.pages[0].quarter_turns = 1;

let shown = original.append(&changes)?;   // nach jeder Änderung, zum Anzeigen
let saved = original.rewrite(&changes)?;  // zum Speichern, wenn nötig
```

- **`Original`** ist die Datei, wie sie geöffnet wurde. Sie wird einmal gelesen und ändert sich nie. Das Öffnen gehört in den Hintergrund, weil es bei großen Dateien bis zu 70 ms dauert, siehe [Zeit](#zeit).
- **`Changes`** ist die vollständige Liste der Änderungen seit dem Öffnen. Sie nennt alle Seiten der neuen Datei in ihrer Reihenfolge, jede mit Drehung, neuen Anmerkungen und dem, was aus vorhandenen wird (`Page::revised`). Wer fehlt, fällt weg. Dazu kommen die Werte ausgefüllter Felder (`fields`) und ob Felder ohne Bild eines bekommen (`draws_fields`).
- **Heraus kommen** die Bytes der ganzen Datei oder ein `EditError`. Dieselben Änderungen ergeben immer dieselben Bytes, außer bei verschlüsselten Dateien: Dort stecken Zufallswerte darin.
- **Positionen** gelten wie in `blatt-text` und `blatt-render`: in Punkten ab der linken oberen Ecke der Seite, so wie das Original sie zeigt.

| Funktion | Aufgabe |
| --- | --- |
| `append` | hängt an. Schnell, prüft das Ergebnis aber nicht |
| `rewrite` | schreibt neu und prüft |
| `check` | öffnet ein Ergebnis und vergleicht die Seitenzahl. Vor dem Speichern eines Anhangs Pflicht |
| `annotations` | die Markierungen und Notizen, die eine Seite schon hat: wo, in welcher Farbe, mit welchem Text, von wem, mit welchen Antworten und was beim Löschen mitgeht. Gibt es auch ohne `Original`, für alle, die nur lesen |
| `undrawn` | wie Markierungen und Notizen aussehen, die kein eigenes Bild haben. Der Renderer zeichnet sie danach |
| `form` | das Formular: Felder mit Art, Wert und Ort, und wie ihr Text gesetzt wird |
| `sheet` | ein einzelnes Feld als winzige PDF. Die App zeichnet es bei jedem Buchstaben |
| `needs_rewrite` | sagt, ob beim Speichern neu geschrieben werden muss: wenn eine Seite oder eine vorhandene Anmerkung weggefallen ist, wenn eine Anmerkung oder ein ausgefülltes Feld jetzt etwas anderes sagt, wenn sich in einem Formular mit XFA-Teil ein Wert ändert, wenn das Original beschädigt ist, und nach dem Umsortieren, wenn Links ihre Seiten nur mit einer Nummer nennen. Das herauszufinden dauert, also nicht auf dem UI-Thread fragen |
| `is_damaged`, `signature` | sagen, was der Nutzer vor dem Speichern wissen sollte. Ein leeres Feld für eine Unterschrift zählt nicht als Signatur. `OpenForm` heißt: zertifiziert, aber das Ausfüllen ist erlaubt |

| Fehler | Bedeutung |
| --- | --- |
| `Encrypted` | Die Datei ist auf eine Art verschlüsselt, die Blatt nicht sicher kennt |
| `WrongKey` | Das Passwort führt zu keinem Schlüssel, der zum Prüfwert in der Datei passt |
| `NoRandomNumbers` | Das System liefert keine Zufallswerte, ohne die sich nichts verschlüsseln lässt |
| `Damaged` | Die Querverweise sind beschädigt, Anhängen geht nicht. Neu schreiben meist schon |
| `NoPageTree` | Der Seitenbaum ist zerstört, und hayro hat etwas für eine Seite gehalten, das keine ist |
| `WrongPageCount` | Das Ergebnis hat eine andere Seitenzahl als verlangt |
| `Unreadable`, `TooLarge`, `InvalidChanges` | hayro kann die Datei nicht lesen, sie würde größer als 2 GB, oder die Änderungen passen nicht zu ihr |

**Erweitern:** Freihand wird eine weitere Variante von `Annotation`. Ihr Aussehen gehört in `Annotation::layers`, daraus entstehen das Bild in der Datei, die Vorschau der App und der Ersatz für fehlende Bilder. Welche vorhandenen Anmerkungen sich ändern lassen, entscheidet `existing.rs`; was zusammengehört und gemeinsam geht, findet es schon für alle Arten.

## So funktioniert es

Gelesen wird nur mit hayro-syntax, also mit demselben Parser, der die Seiten zeichnet. Jedes Objekt wird aus dem neu geschrieben, was hayro verstanden hat, nie aus den Bytes der Datei kopiert. Nur der Inhalt von Datenblöcken (Bilder, Schriften, Seiteninhalte) bleibt, wie er ist.

| Modul | Aufgabe |
| --- | --- |
| `changes` | was sich ändern lässt |
| `original` | öffnen, prüfen, Fehler |
| `append`, `rewrite` | die beiden Wege |
| `pages` | Seiten und Seitenbaum |
| `annotation` | Markierungen und Notizen zeichnen und beschreiben, neue wie geänderte |
| `existing` | Anmerkungen, die schon in der Datei stehen, und was zu ihnen gehört |
| `form` | Formulare lesen, Text setzen, Felder zeichnen und ausfüllen |
| `xref` | Querverweise lesen und schreiben |
| `missing` | Nummern finden, die die Datei benutzt, ohne das Objekt zu haben |
| `traces` | was sonst noch von den Seiten erzählt: Links, Namen, Gliederung, Formular, Struktur für Screenreader, gemeinsame Ressourcen, Seitennamen |
| `value` | Werte, die anders sind als im Original |
| `write` | einzelne Werte und Objekte schreiben |
| `id` | die Kennung der Datei (`/ID`) |
| `signed` | ob jemand die Datei signiert hat, was das erlaubt und sperrt, und das Siegel von Adobe, das bei jeder Änderung geht |
| `protection` | verschlüsselt, was in eine geschützte Datei kommt |

### Anhängen

- **Angehängt werden** nur geänderte und neue Objekte, dazu neue Querverweise in der Form, die die Datei schon benutzt (Tabelle oder Stream). Ohne Änderung kommt das Original zurück.
- **Querverweise liest Blatt noch einmal selbst.** hayro sagt weder, welche Form sie haben, noch ob es sie reparieren musste. Diese zweite Prüfung ist mit Absicht strenger: Jeder Eintrag muss auf sein Objekt zeigen. Im Zweifel gilt die Datei als beschädigt und wird nicht ergänzt.
- **Neue Nummern** beginnen über der höchsten, die in irgendeinem Teil der Datei vorkommt. `/Size` allein reicht nicht, `pdfjs-mmtype1` gibt dort weniger an, als es enthält.
- **Verweise ins Leere** sind in PDFs erlaubt und bedeuten „nichts“. Ihre Nummern vergibt Blatt nicht. Sonst zeigte so ein Verweis plötzlich auf das neue Objekt, und eine Markierung stünde auch auf einer fremden Seite.
- **Umsortiert** bekommt die Datei einen flachen Seitenbaum. Was eine Seite vom alten Baum geerbt hat (Größe, Ausschnitt, Drehung, Schriften und Bilder), steht danach bei ihr selbst. Seitennamen gehen mit ihren Seiten mit.

### Neu schreiben

- **Hinein kommt,** was vom Katalog und von den verbliebenen Seiten aus erreichbar ist. Alles bekommt neue Nummern.
- **Gelöschte Seiten** bleiben draußen, und mit ihnen alles, was sonst von ihnen erzählt: Links, Lesezeichen und Namen, die zu ihnen führen, ihre Formularfelder, ihr Text für Screenreader und Bilder, die nur sie benutzt haben. Einzelheiten stehen in [seiten-loeschen.md](seiten-loeschen.md#speichern).
- **Gepackt** werden je 200 Objekte zusammen, die Querverweise ebenso. Die Datei braucht deshalb mindestens PDF 1.5.
- **Titel, Autor, Datum und eigene Zusatzfelder** der Dokumentinfo bleiben erhalten. Bei beschädigten Dateien ist nicht sicher, welche Dokumentinfo gilt; dort bleiben nur die Felder, die der PDF-Standard nennt.
- **Beschädigte Dateien** sind danach wieder heil. Drei Testdateien öffnet Windows erst in der neuen Fassung.

### Markierung

- **Der Textmarker** multipliziert seine Farbe mit der Seite, damit der Text durchscheint. Das Erscheinungsbild ist dafür keine Transparenzgruppe: Das veröffentlichte hayro rechnet eine Gruppe für sich allein, und die Markierung würde in anderen Programmen, die es benutzen, den Text verdecken. Blatt selbst zeichnet auch solche Gruppen richtig, siehe [vendor/README.md](../vendor/README.md#hayro). Der Versuch hatte diesen Fehler. Er fiel nicht auf, weil dort nur gezählt wurde, ob sich Pixel ändern, und nicht, wie.
- **Linien** decken. Ihre Lage kommt aus der Höhe der Textzeile, schräg laufender Text bekommt also schräge Linien.
- **Flächen** (`Quad`) sind Vierecke in Leserichtung und dürfen schräg liegen. Alle Flächen einer Markierung werden auf einmal gefüllt, damit überlappende Zeilen nicht doppelt gefärbt sind.
- **Ohne Angaben zur Person:** Eine neue Markierung nennt weder Verfasser noch Datum.

### Vorhandene Anmerkungen

- **Umfärben** ersetzt Farbe und Erscheinungsbild. Kommentar, Verfasser und alles andere bleiben. Es wird angehängt.
- **Verschieben** geht nur bei Notizen. Ihr Fenster geht mit. Auch das wird angehängt.
- **Ein anderer Text** zählt wie Löschen: Gespeichert wird neu, und vom alten bleibt nichts übrig. Wo er überall stehen kann, steht in [notizen.md](notizen.md#wenn-sich-ein-text-ändert).
- **Löschen** nimmt mit, was dazugehört: Kommentar, Fenster, Antworten und Antworten darauf, und was ein Programm als eine Anmerkung behandelt (`/RT /Group`). Auch das Element in der Struktur für Screenreader geht. Gespeichert wird dann neu geschrieben.
- **Steht dieselbe Anmerkung auf zwei Seiten,** bleibt sie auf der anderen stehen.

### Formulare

- **Ausfüllen** ändert den Wert und zeichnet das Feld neu. War es leer und hat das Formular keinen XFA-Teil, wird angehängt, sonst neu geschrieben, damit der alte Wert verschwindet. Wo er überall stehen kann, steht in [formulare.md](formulare.md#alte-werte).
- **Felder ohne Bild** bekommen eines, sobald `draws_fields` gesetzt ist.
- **Passwörter** nimmt `Changes::forget_passwords` vor dem Speichern heraus.

### Verschlüsselte Dateien

Was hinzukommt, verschlüsselt Blatt wie den Rest der Datei, siehe [verschluesselt-speichern.md](verschluesselt-speichern.md). Wer hier etwas ergänzt, muss nur eines beachten: Objekte gehen durch `Tail::add` und `Tail::add_stream` beim Anhängen, durch `File::add` und `File::add_stream` beim Neuschreiben. Dort werden sie verschlüsselt, vorher ist alles lesbar.

Ob eine Datei verschlüsselt ist, zeigt `/Encrypt` in allen Teilen der Querverweise, bei beschädigten Dateien an beliebiger Stelle. Beim Neuschreiben kommt eine Gegenprobe dazu: Hat hayro einen Datenblock entschlüsselt, obwohl die Datei als unverschlüsselt gilt, oder umgekehrt, bricht Blatt ab.

## Geprüft

Die Zahlen in diesem Abschnitt sind die von Schritt 21, ohne verschlüsselte Dateien. Schritt 28 hat nachgeprüft, dass alle unverschlüsselten Dateien Byte für Byte dasselbe ergeben.

### Mit hayro

`check` ändert jede Datei des Korpus auf sechs Arten und vergleicht die Bilder Pixel für Pixel.

| | richtig | beschädigt | verschlüsselt | öffnet Blatt nicht |
| --- | ---: | ---: | ---: | ---: |
| Anhängen: Seite 1 markiert, Seite 1 gedreht, Seiten umgekehrt ohne die erste | 83 | 5 | 8 | 4 |
| Neu schreiben: unverändert, Seite 1 markiert, Seiten umgekehrt ohne die erste | 87 | 1 | 8 | 4 |

- **Markierung:** Innerhalb hat jedes Pixel die alte Farbe mal der des Markers, außerhalb bleibt alles gleich. Auf 24 der 83 Seiten rundet hayro außerhalb anders, sobald etwas durchscheint, um höchstens 5 von 255 Stufen. Zu sehen ist das nicht.
- **Drehung:** Maße und Richtung stimmen.
- **Reihenfolge und unveränderte Seiten:** Erste, mittlere und letzte Seite haben genau dieselben Pixel.
- **Nichts zu sehen** ist auf zwei Seiten von der Markierung (schwarz und rot) und auf dreien von der Richtung der Drehung (quadratisch oder symmetrisch).

**Gegenprobe:** Mit absichtlich falschen Änderungen fallen alle Dateien durch, auf denen ein Fehler zu sehen sein kann:

| Fehler | fällt auf |
| --- | --- |
| Markierung an falscher Stelle, nicht auf der schwarzen Seite | 82 von 82, neu geschrieben 86 von 86 |
| falsche Drehrichtung | 80 von 80 |
| falsche Seiten, nur bei mehreren möglich | 21 von 21, neu geschrieben 23 von 23 |
| neu geschrieben, alle Seiten gedreht | 87 von 87 |

Der Versuch aus [bearbeiten.md](bearbeiten.md) kam auf 82 und 94 Dateien. Die Unterschiede:

- **`pdfjs-scan-bad`** lässt sich jetzt ergänzen. Hinter ihrem Ende steht nur Müll.
- **`qpdf-bad-content`** ist nicht nur beschädigt, sondern auch verschlüsselt.
- **Neu geschrieben** hatte der Versuch auch diese Datei und sechs weitere verschlüsselte, und zwar unverschlüsselt. Genau das verhindert Blatt jetzt. Es bleiben 87 von 88.
- **`derived-p17-truncated`** ist die 88. Datei. Dort findet hayro 3.120 „Seiten“, die meisten sind Anmerkungen. Blatt lehnt sie schon vor dem Schreiben ab (`NoPageTree`), weil die Seitenzahl allein nicht genügt: Schriebe man alle 3.120 in einen neuen Baum, wären es danach auch wieder 3.120.

### Mit Windows

`tools/check-with-windows.ps1` öffnet dieselben Dateien mit dem PDF-Leser von Windows.

- **84 der 87** neu schreibbaren Originale kann Windows öffnen, und davon auch jede geänderte Fassung, mit der richtigen Seitenzahl.
- **Pixelgleich** mit dem Original sind neu geschrieben 81 Dateien. Die drei übrigen zeichnet Windows schon unverändert jedes Mal etwas anders.
- **Die Markierung** scheint auch dort durch. Nur bei zwei der drei schwankenden Dateien weichen einzelne Pixel ab, höchstens vier.
- **Die drei Originale,** die Windows ablehnt, öffnet es nach dem Neuschreiben.

### Mit verfälschten Dateien

Ein eigener Test verfälscht sechs kleine PDFs je 4.000-mal an ein bis acht Stellen: andere Bytes und Zahlen, fehlende, doppelte und abgeschnittene Teile, Schlüsselwörter an falscher Stelle. Die Fehler hängen nur von einem Startwert ab und sind in jedem Lauf dieselben. Dazu kommen 20.000 verfälschte Fassungen der Korpusdateien.

Nichts stürzt ab, nichts hängt, und was neu geschrieben wurde, ist danach heil, auch ohne eine der Seiten. Am längsten dauerte eine Datei mit 0,4 s. Auch jeder Anhang hat die richtige Seitenzahl.

### Größe

Die 87 neu geschriebenen Dateien haben zusammen 114,4 statt 116,6 MB. Der Versuch kam auf 132 MB. Drei wachsen um 25 bis 32 Byte, das sind höchstens 0,3 %, alle anderen schrumpfen. Eine Ausnahme von der Grenze von 10 % gibt es also nicht. Textlastige Dateien wie die Steuerformulare schrumpfen auf 91 bis 98 %, Scans bleiben gleich.

Der Anhang für eine Markierung ist 0,6 bis 1,7 KB groß, der für 1.298 umgekehrte Seiten 264 KB.

### Zeit

Core i9-12900KF, Release-Build mit LTO, 83 Dateien, Median aus 11 Läufen, beim Zeichnen und Neuschreiben aus 3. Geplant waren 0,1 ms im Median und 11,9 ms bei 1.298 Seiten.

| | Anhang, Kopie, Öffnen | mit Zeichnen (72 dpi) | Neu schreiben und prüfen |
| --- | ---: | ---: | ---: |
| Median der 83 Dateien | 0,03 ms | 1,6 ms | 0,1 ms |
| 1.298 Seiten, 15 MB | 10,7 ms | 13,4 ms | 36 ms |
| Zeitschrift, gescannt, 18 MB | 3,8 ms | 140 ms | 7 ms |
| Langsamste beim Neuschreiben: `irs-p17-2023`, 142 Seiten | 3,6 ms | 9 ms | 207 ms |

- **79 der 83 Dateien** bleiben mit Zeichnen unter 50 ms.
- **Beim Neuschreiben** kostet das Packen die meiste Zeit. Es fällt nur beim Speichern an.
- **Das Original zu lesen** kostet einmal beim Öffnen im Median 0,03 ms, bei 1.298 Seiten 19 ms und bei zwei Steuerformularen mit über 70.000 Objekten bis zu 70 ms. Blatt sieht dabei jedes Objekt durch, um Verweise ins Leere zu finden.

### Selbst nachmessen

Der Korpus kommt mit `tools\fetch-corpus.ps1`.

```powershell
cargo run --release -p blatt-pdf --example corpus -- check --out target\changed corpus
```

```powershell
powershell -ExecutionPolicy Bypass -File tools\check-with-windows.ps1 -Changed target\changed
```

```powershell
cargo run --release -p blatt-pdf --example corpus -- check --break corpus
```

```powershell
cargo run --release -p blatt-pdf --example corpus -- delete corpus
```

```powershell
cargo run --release -p blatt-pdf --example corpus -- marks corpus
```

```powershell
cargo run --release -p blatt-pdf --example corpus -- notes corpus
```

```powershell
cargo run --release -p blatt-pdf --example corpus -- damage --rounds 200 corpus
```

```powershell
cargo run --release -p blatt-pdf --example corpus -- time corpus
```

Alle anderen Tests laufen ohne Korpus mit `cargo test -p blatt-pdf`.

## Bekannte Lücken

**Nicht geprüft**

- Acrobat, Edge, Firefox und Vorschau auf dem Mac. Das ist für Schritt 31 geplant.
- Digital signierte Dateien. Neu schreiben macht jede Signatur ungültig, Anhängen kann es auch. Die App warnt davor; was andere Programme danach zur Signatur sagen, ist nicht geprüft.
- PDF/A und andere Normen für Archive. Nach dem Neuschreiben kann eine Datei sie verletzen, weil PDF/A-1 keine gepackten Objekte erlaubt.
- Pixelvergleiche gibt es je Datei nur für bis zu drei Seiten. Die übrigen Seiten sind nur gezählt.
- Dateien über 20 MB und der Speicherbedarf.

**Fehlt**

- Das Änderungsdatum der Datei bleibt das alte. `blatt-pdf` kennt keine Uhr, weil dieselben Änderungen dieselben Bytes ergeben sollen; das Datum müsste mit den Änderungen hereinkommen.
- Bei Dateien, deren Querverweise im Kreis führen (`qpdf-append-xref-loop`), hängt Blatt an, ohne sie zu reparieren. Jeder Leser muss sie weiter selbst durchsuchen.
