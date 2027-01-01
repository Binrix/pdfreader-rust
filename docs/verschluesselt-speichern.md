# Geschützte Dateien ändern und speichern

Stand: 31. Dezember 2026 · Schritt 28 aus dem [Fahrplan](fahrplan.md), geplant in [bearbeiten.md](bearbeiten.md)

Blatt ändert jetzt auch verschlüsselte PDFs. Was dazukommt, wird verschlüsselt wie der Rest der Datei: mit demselben Schlüssel und demselben Verfahren.

Kurzfassung: Passwörter und Verbote bleiben, wie sie sind. Das gilt für RC4, AES-128 und AES-256, beim Anhängen und beim Neuschreiben. Alle Verfahren kommen aus RustCrypto, eigener Code sind nur die Regeln des PDF-Standards. .NET entschlüsselt alle geprüften Dateien richtig, und der PDF-Leser von Windows öffnet jede, deren Original er öffnet. Passt der Schlüssel nicht oder ist das Verfahren unbekannt, speichert Blatt nicht. Unverschlüsselte Dateien ergeben dieselben Bytes wie vorher, und Start und Speichern sind so schnell wie vorher.

## Bedienung

Es ist nichts dazuzulernen: Nach dem Passwort geht alles wie bei jeder anderen Datei, siehe [drehen-speichern.md](drehen-speichern.md#bedienung). Beim nächsten Öffnen gelten dieselben beiden Passwörter.

| Geöffnet mit | Seiten ändern |
| --- | --- |
| Benutzerpasswort oder ohne Passwort | wenn das Dokument es erlaubt |
| Eigentümerpasswort | immer. In der Datei bleibt das Verbot für alle anderen bestehen |

| Meldung | Wann |
| --- | --- |
| „The author of this document does not allow changing it“ | Das Dokument verbietet jede Änderung, und das Passwort war nicht das des Eigentümers. Verbietet es nur Seiten oder nur Anmerkungen, sagt Blatt das beim jeweiligen Werkzeug, siehe [text-markieren.md](text-markieren.md#verbote) |
| „This document is encrypted, and Blatt cannot change such files yet“ | Blatt kennt die Art der Verschlüsselung nicht sicher, zum Beispiel ein unbekanntes Verfahren |
| „The encryption of this document is damaged, and Blatt could not protect the changes“ | Die Datei ließ sich öffnen, aber der Schlüssel passt nicht zu ihrem Prüfwert |

Mit einem Zertifikat verschlüsselte Dateien öffnet Blatt wie bisher gar nicht erst.

## Pakete

| Paket | Wofür |
| --- | --- |
| `aes` 0.9.4, `cbc` 0.2.1 | AES mit 128 und 256 Bit |
| `rc4` 0.2.0, `md-5` 0.11.0 | nur für Dateien, die sie schon benutzen. Beide gelten als gebrochen |
| `sha2` 0.11.3 | Passwörter prüfen bei AES-256 |
| `getrandom` 0.4.4 | Zufallswerte vom Betriebssystem |

Dazu kommen zehn Unterpakete: `block-buffer`, `block-padding`, `cipher`, `cpubits`, `cpufeatures`, `crypto-common`, `digest`, `hybrid-array`, `inout` und `typenum`. In `Cargo.lock` sind 15 neu, `getrandom` stand schon darin. Alle stehen unter MIT oder Apache 2.0, siehe [lizenzen.md](lizenzen.md).

Selbst geschriebene Verfahren gibt es in Blatt nicht mehr. Auch das MD5 und RC4 der Passwortabfrage ist ersetzt, und die Skripte für die Testdateien nehmen RC4 jetzt von Windows. hayro entschlüsselt beim Lesen weiter mit seinem eigenen Code.

## So funktioniert es

```
hayro liest und entschlüsselt ─→ Objekt schreiben, noch lesbar ─→ Texte und Daten verschlüsseln ─→ Datei
```

**Verschlüsselt wird ganz am Ende,** wenn ein Objekt fertig ist und seine Nummer in der neuen Datei feststeht. `blatt-pdf` geht dann alle Texte des Objekts durch. Wer später Notizen oder Formularfelder ergänzt, kann einen Text also nicht vergessen.

| Ort | Aufgabe |
| --- | --- |
| Crate `blatt-crypt` | die Regeln von ISO 32000-2. `Encryption` ist, was die Datei über sich sagt, `Key` der Schlüssel mit den Verfahren. Auch die Prüfung des Eigentümers in `blatt-text` steht jetzt hier |
| `blatt-pdf`: `protection` | verschlüsselt fertige Objekte und liest alte Datenblöcke |
| `blatt-pdf`: `Original::open` | nimmt jetzt ein `PdfFile`, also die Datei mit ihrem Passwort |
| `blatt-file`: `PdfFile::with_data` | neue Bytes, dasselbe Passwort. So geht es zwischen zwei Fassungen nicht verloren |

### Der Schlüssel

1. **Berechnen:** aus dem Passwort, als das des Benutzers oder des Eigentümers. Wie hayro versucht Blatt danach das leere Passwort.
2. **Prüfen:** bis AES-128 gegen `/U`, bei AES-256 zuerst das Passwort gegen `/O` oder `/U` und dann den Schlüssel gegen `/Perms`. Fehlt der Prüfwert oder passt er nicht, ist Schluss.
3. **Vor dem Speichern** öffnet Blatt das Ergebnis noch einmal mit demselben Passwort. Kommt nicht derselbe Schlüssel heraus oder ist die Datei gar nicht verschlüsselt, wird sie nicht gespeichert.

### Regeln

| Teil | Was Blatt tut |
| --- | --- |
| RC4 und AES-128 | Jedes Objekt hat einen eigenen Schlüssel, der von seiner Nummer abhängt. Beim Neuschreiben ändern sich die Nummern, deshalb wird alles entschlüsselt und neu verschlüsselt |
| AES | Vor jedem Text und jedem Datenblock steht ein neuer Zufallswert |
| Getrennte Verfahren für Texte und Datenblöcke | werden beachtet. Sind sie verschieden, packt Blatt keine Objekte zusammen: Gepackte Texte bekämen sonst das Verfahren der Datenblöcke |
| `/Crypt` und `Identity` | Nennt ein Datenblock sein Verfahren selbst, bleibt es dabei |
| `/EncryptMetadata false` | Die Metadaten des Dokuments bleiben für alle lesbar. Bei Seiten und Bildern machen es Programme verschieden, dort sieht Blatt nach, ob sie lesbar sind |
| Nur Anhänge verschlüsselt | Der Anhang bleibt es. Neuer Text ist dann lesbar wie der vorhandene |
| `/Encrypt`, `/ID`, Querverweise | werden nie verschlüsselt. `/Encrypt` behält seinen Inhalt, die erste Hälfte von `/ID` auch, denn sie gehört zum Schlüssel. Fehlt sie, bleibt sie leer |
| Zweite Hälfte von `/ID` | ist sonst ein Hash des Inhalts. Beim Neuschreiben geht hier ein Zufallswert mit ein, sonst ließe sich damit prüfen, ob man den Inhalt richtig geraten hat |
| `/Contents` einer Signatur | bleibt lesbar, wie es der Standard verlangt |
| Katalog | wird nicht mit anderen Objekten gepackt. Sonst öffnet Windows eine neu geschriebene Datei mit RC4 und Passwort nicht |
| Schlüssel unter 128 Bit mit AES-128 | werden mit Nullen aufgefüllt wie bei hayro und pdf.js, obwohl das in keinem Standard steht |

### Wann Blatt ablehnt

- Der Schlüssel passt nicht zum Prüfwert.
- Ein Verfahren ist unbekannt, auch wenn hayro die Datei trotzdem öffnet und das Verfahren für „keines“ hält.
- `/Encrypt` verweist auf andere Objekte, oder nur ein älterer Teil der Datei enthält es.
- hayro hat nicht entschlüsselt, obwohl die Datei als verschlüsselt gilt.
- Beim Neuschreiben: Für Anhänge gilt ein eigenes Verfahren, aber der Anhang nennt es nicht. Dann ist nicht sicher, womit er verschlüsselt ist.

## Messwerte

Core i9-12900KF, RTX 5090, 2560×1440 bei 280 Hz, NVMe-SSD, Release-Build mit LTO. „Vorher“ ist `2b376da`, beide Programme liefen abwechselnd.

**Unverschlüsselte Dateien, Start,** `--startup`, je 20 Läufe, Median (Spanne):

| | `irs-p17-2023` vorher | nachher | `pdfjs-tracemonkey` vorher | nachher |
| --- | --- | --- | --- | --- |
| Erstes Bild, scharf | 147 ms (141–153) | 145 ms (141–153) | 145 ms (140–149) | 145 ms (141–151) |
| Fenster sichtbar | 161 ms (155–167) | 159 ms (155–166) | 159 ms (153–164) | 159 ms (154–165) |
| Privater Speicher | 123 MB | 123 MB | 114 MB | 114 MB |

**Unverschlüsselte Dateien, Speichern,** je 14-mal:

| | vorher | nachher |
| --- | --- | --- |
| `irs-p17-2023`, 3 MB | 9 ms (8–14) | 9 ms (8–14) |
| Zeitschrift, gescannt, 18 MB | 18 ms (17–18) | 17,5 ms (17–22) |

**Verschlüsselte Dateien** mit 18 MB, nur `blatt-pdf`, Median aus 3, beim Anhängen aus 11 Läufen:

| | Datei lesen | Anhängen | Neu schreiben und prüfen |
| --- | ---: | ---: | ---: |
| RC4, 128 Bit | 0,1 ms | 4,2 ms | 68 ms |
| AES-128 | 0,1 ms | 3,7 ms | 87 ms |
| AES-256, Revision 5 | 0,04 ms | 3,9 ms | 116 ms |
| AES-256, Revision 6 | 8,0 ms | 4,0 ms | 124 ms |
| zum Vergleich: unverschlüsselt, 18 MB | 0,8 ms | 3,5 ms | 7 ms |

- **Revision 6** rechnet mit Absicht lange. Das kostet nach jeder Änderung rund 7 ms, weil hayro die neue Fassung mit dem Passwort öffnet.
- **Neu schreiben** muss jeden Datenblock entschlüsseln und wieder verschlüsseln. In der App kommt das nach dem Löschen von Seiten vor und bei beschädigten Dateien.
- **Eigentümer erkennen** dauert bei Revision 6 noch 0,8 bis 1,3 statt 6 bis 11 ms, sonst höchstens 0,03 ms.
- **Programmgröße:** 25,01 statt 24,86 MB, also 148 KB mehr (ohne Feature `bench`).

## Geprüft

- **Testdateien aus fremder Hand:** `tools/make-locked-pdfs.ps1` schreibt sie mit den Hashes und dem AES von .NET und dem RC4 von Windows. Neu sind fünf: ohne Passwort zu öffnen, eine davon ohne `/ID`; mit zu kurzem Schlüssel; nur der Anhang verschlüsselt; und eine mit zwei Verfahren, lesbaren Metadaten und Signatur.
- **Beide Schreibwege mit hayro,** für RC4 mit 40 und 128 Bit, AES-128 und AES-256 in Revision 5 und 6: Beide Passwörter öffnen das Ergebnis, falsche nicht. Inhalt, Verbote und `/Encrypt` sind dieselben. Auch was Blatt geschrieben hat, lässt sich noch einmal ändern.
- **Nichts Lesbares:** Ein Test liest die neuen Teile ohne Passwort, auch hexadezimale Texte und gepackte Datenblöcke, und findet keinen Text. In einer unverschlüsselten Datei findet derselbe Test alles.
- **Zufallswerte:** In je 40 geschriebenen Dateien pro Verfahren kam keiner zweimal vor.
- **Gegenprobe:** Acht Fehler, absichtlich eingebaut, fallen alle auf, darunter Texte unverschlüsselt lassen, falsche Objektnummer, kein Zufall und Signatur mitverschlüsselt.
- **Mit .NET:** `tools/check-encryption-with-dotnet.ps1` liest die Dateien mit eigenem Code, leitet den Schlüssel aus dem Passwort ab und entschlüsselt sie. Bei 42 Fassungen von sieben Korpusdateien und 60 der Testdateien steht genau das darin, was im Original steht, dazu die neue Markierung.
- **Mit dem PDF-Leser von Windows:** Er öffnet alle geänderten Fassungen der Dateien, die er auch im Original öffnet, mit beiden Passwörtern und pixelgleich. Revision 6 kennt er nicht, und die Datei mit zwei Verfahren öffnet er auch im Original nicht.
- **Testkorpus:** Alle 510 geänderten Fassungen der unverschlüsselten Dateien sind Byte für Byte gleich wie vorher. Von den neun verschlüsselten lassen sich sieben ändern, pixelgleich. `qpdf-bad-content` lehnt Blatt ab: Sie ist beschädigt und nennt ein Verfahren, das es nicht gibt. `pdfjs-encrypted-attachment` öffnet hayro nicht.
- **Über den Code der App** ließen sich 91 der 100 Dateien drehen und speichern, vorher 87. Zwei verbieten es.
- **Zufällig beschädigt:** 4.000 Fassungen einer kleinen und 2.100 der Korpusdateien, ohne Absturz.
- **Im Fenster,** mit Kopien und eigenem `APPDATA`: falsches und richtiges Passwort, Drehen, Speichern, Rückgängig und wieder Speichern (danach ist die Datei gleich dem Original), Wiederholen, Wiederöffnen mit dem anderen Passwort, die Warnung vor der Signatur, alle Meldungen aus der Tabelle bis auf die zum unbekannten Verfahren. Danach stand kein Passwort in den Einstellungen. Gespeichert wurden elf Dateien, .NET und Windows haben sie geprüft wie oben.
- **Zusammen mit dem Löschen und Verschieben** ([seiten-loeschen.md](seiten-loeschen.md)), nach dem Zusammenführen beider Schritte: Aus den sieben mehrseitigen verschlüsselten Korpusdateien lassen sich Seiten löschen, ohne dass etwas davon übrig bleibt. Eine eigene Testdatei nennt jede ihrer drei Seiten auch in Gliederung, Zielnamen, Struktur und Formular und hat für alle lesbare Metadaten mit einem Vorschaubild. Nach dem Löschen steht nichts mehr über die Seite darin, und ohne Passwort ist nur lesbar, was es vorher war. .NET und der PDF-Leser von Windows bestätigen das. Im Fenster mit dieser Datei durchgespielt: Passwort, löschen, speichern, rückgängig, wieder speichern (danach ist die Datei gleich dem Original), verschieben.

Selbst prüfen, zuerst die Dateien schreiben:

```powershell
cargo run --release -p blatt-pdf --example corpus -- check --out target\changed crates\blatt-testkit\src\locked
```

```powershell
powershell -ExecutionPolicy Bypass -File tools\check-encryption-with-dotnet.ps1 -Changed target\changed -Corpus crates\blatt-testkit\src\locked
```

```powershell
powershell -ExecutionPolicy Bypass -File tools\check-with-windows.ps1 -Changed target\changed -Corpus crates\blatt-testkit\src\locked
```

## Bekannte Lücken

**Nicht geprüft**

- Acrobat, Edge, Firefox und Vorschau auf dem Mac. Das ist für Schritt 31 geplant; dort kommt auch Revision 6 zum ersten Mal in ein anderes Programm als Blatt.
- Linux und macOS: nicht übersetzt. Eigenen Code je System gibt es in diesem Schritt nicht.
- Neu schreiben über die App bei geschützten Dateien, die beschädigt sind. Geprüft ist es in `blatt-pdf`.
- Echte Dateien, die signiert und verschlüsselt zugleich sind. Es gibt nur die selbst gemachte.

**Fehlt**

- **Eigentümerpasswort nachreichen:** Öffnet sich eine Datei ohne Passwort und verbietet das Ändern, kommt auch ihr Eigentümer in Blatt nicht daran vorbei, siehe [passwort.md](passwort.md#bekannte-lücken).
- **Kaputtes Dateiende bis AES-128:** Findet Blatt `/ID` nicht, lässt sich der Schlüssel nicht prüfen, und die Datei bleibt, wie sie ist. Bei AES-256 geht es.

**Liegt am Format**

- **RC4** kennt keinen Zufallswert. Wer zwei Fassungen derselben Datei hat, kann aus dem Unterschied auf den Text schließen. Das ist einer der Gründe, warum das Verfahren als gebrochen gilt.
- **Namen und Zahlen** verschlüsselt PDF nie, solange ein Objekt nicht gepackt ist. Dass eine Seite gedreht oder markiert ist und wo, ist also zu sehen, der Text darin nicht.
