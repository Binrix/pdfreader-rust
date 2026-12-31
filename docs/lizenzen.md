# Lizenzen der Abhängigkeiten

Stand: 31. Dezember 2026 · Schritt 17 aus dem [Fahrplan](fahrplan.md), ergänzt mit Schritt 28 · **Keine Rechtsberatung**

Blatt zeigt unter „About Blatt“ → „Licenses“ alles an, was von anderen im Programm steckt, mit den Texten aller Lizenzen. Für Windows sind das 238 Pakete, die Standardbibliothek von Rust und sechs weitere Teile wie Schriften und Zeichentabellen.

**Kein Hindernis unter Windows und macOS:** Alle Lizenzen erlauben die Weitergabe, solange die Texte mitkommen. Unter Linux ist ein Punkt offen, siehe [unten](#offen).

## Was wirklich im Programm steckt

In die Liste gehört nur, was im fertigen Programm landet. `Cargo.lock` nennt gut 600 Pakete, aber für alle Systeme und samt allem, was nur beim Bauen, Testen und Messen gebraucht wird.

| | Windows | Linux | macOS |
| --- | --- | --- | --- |
| Pakete im Programm | 238 | 324 | 246 |
| verschiedene Lizenztexte | 49 | 66 | 50 |

**Aus den Spikes ist nichts im Programm übrig.** Geprüft am 29. Dezember 2026:

| Was | Stand |
| --- | --- |
| Direkte Abhängigkeiten der App und ihrer Crates | Alle werden im Code benutzt (`-Wunused-crate-dependencies` ohne Meldung, dazu von Hand nachgesehen) |
| PDFium (`blatt-render-pdfium`, `tools/fetch-pdfium.ps1`) | Nicht im Programm. Bleibt für den Vergleich mit hayro, mit acht Paketen, die sonst nichts braucht |
| `tools/render-spike` | Nicht im Programm. Misst die Renderer und wird nach jeder neuen Version von hayro gebraucht |
| Prototypen mit Slint und iced (`spikes/`) | Entfernt, liegen in der Git-Historie |
| `blatt-pdf`, `blatt-doc`, `blatt-save` | Seit Schritt 22 im Programm. Sie bringen kein neues Paket mit: `hayro-syntax`, `miniz_oxide` und `windows` waren über hayro und Slint schon da |
| `blatt-crypt` | Seit Schritt 28 im Programm, mit 15 neuen Paketen von RustCrypto und `getrandom`, alle unter Apache 2.0. Welche das sind, steht in [verschluesselt-speichern.md](verschluesselt-speichern.md#pakete) |
| `blatt-api`, `blatt-plugin-host` | Nicht im Programm. Keine Reste, sondern der Anfang der Erweiterungen, ohne fremde Pakete |

## Welche Lizenzen

Viele Pakete bieten mehrere Lizenzen an. Blatt nutzt sie dann unter Apache 2.0, weil deren Text für alle derselbe ist. Unter Windows ergibt das:

| Lizenz | Pakete | Pflicht |
| --- | --- | --- |
| Apache 2.0 | 166 | Text mitgeben |
| MIT, BSD, ISC | 36 | Text mit Copyright mitgeben |
| Unicode 3.0 | 22 | Text mitgeben |
| Slint Royalty-free 2.0 | 7 | `AboutSlint` im Programm, siehe [lizenz-slint.md](lizenz-slint.md) |
| Zlib, Boost | 5 | für Programme keine, der Text ist trotzdem dabei |
| zwei zugleich | 2 | beide Texte mitgeben |

Diese Teile haben eine eigene Lizenz, die cargo nicht kennt:

| Teil | Steckt in | Lizenz |
| --- | --- | --- |
| Foxit-Schriften, Ersatz für die Standardschriften von PDF | `hayro-font` | BSD |
| CMaps von Adobe, für chinesische, japanische und koreanische Schriften | `hayro-cmap` | BSD |
| Adobe Glyph List | `read-fonts` | BSD |
| Farbprofil CGATS001 | `hayro-interpret` | CC0 |
| Aus Chromium abgeleitete Teile | `accesskit` | BSD |
| Logo „Made with Slint“ | `slint` | CC BY-ND 4.0 |
| Schrift Cantarell, Wayland-Protokolle | nur Linux | OFL, MIT, LGPL |

## Die Listen neu schreiben

Nach jeder Änderung an einer Abhängigkeit, auch nach `cargo update`:

```powershell
cargo run -p licenses
```

Das schreibt `crates/blatt-app/licenses/windows.txt`, `linux.txt` und `macos.txt`; jedes Programm enthält nur die Liste seines Systems. `cargo test` schlägt fehl, wenn sie nicht mehr stimmen.

- **Neue Lizenz:** Steht sie nicht in `ACCEPTED`, bricht das Werkzeug ab. So kommt keine unbemerkt dazu.
- **Fehlender Text:** 13 Pakete liefern den nötigen Text nicht mit, drei davon betreffen Windows. Er kommt dann aus einem Paket derselben Autoren oder aus `tools/licenses/texts`, übernommen aus deren Repository. Auch hier bricht das Werkzeug ab, wenn einer fehlt oder nicht zur Lizenz passt.
- **Teile mit eigener Lizenz:** Liegt eine Lizenzdatei im Paket, findet das Werkzeug sie selbst. Eine Schrift oder Tabelle ohne solche Datei fällt nicht auf; nach einer neuen Version von hayro oder Slint lohnt sich ein Blick auf `include_bytes!`.

`cargo-about` leistet Ähnliches, kennt aber eingebettete Schriften und Tabellen nicht und wäre ein weiteres Programm, das jeder installieren muss. Das eigene Werkzeug hat keine Abhängigkeiten.

## Geprüft

- **Vollständigkeit:** Die Liste für Windows nennt genau die Pakete, die `cargo tree` ohne Bauhilfen für das Programm nennt.
- **Im Fenster** unter Windows, mit Mausklick und Tastatur, auch bei 640 × 440 Pixeln: öffnen, blättern mit Bild ab, Pos1 und Ende, zurück mit Esc. Nur im dunklen Aussehen und nicht mit einem Screenreader.
- **Start:** erste Seite scharf nach 149 statt 148 ms (Median aus je 20 Läufen, Streuung 145 bis 158 ms), Speicher gleich. Das Programm ist von 23,5 auf 23,9 MB gewachsen (mit Feature `bench`). Die Liste entsteht erst beim Öffnen.

## Offen

- **Linux, Plasma-Protokolle:** `wayland-protocols-plasma` enthält Code, der aus Dateien unter LGPL 2.1 entsteht. winit bringt das Paket mit. Vor einer Weitergabe für Linux ist zu klären, was das verlangt oder ob es sich weglassen lässt.
- **Linux und macOS:** Die Listen stimmen mit dem überein, was cargo für diese Systeme nennt. Gebaut wird Blatt dort seit dem 29. Dezember 2026, siehe [pipeline.md](pipeline.md).
- **`dispatch`** (nur macOS): Auch das Repository enthält keinen Lizenztext. Die Liste nimmt den üblichen Text der MIT-Lizenz mit dem Namen des Autors.
