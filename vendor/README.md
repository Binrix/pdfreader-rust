# Eigene Kopien fremder Crates

Zwei Crates liegen hier als Quelltext mit kleinen Änderungen. `[patch.crates-io]` in der obersten `Cargo.toml` setzt sie an die Stelle der veröffentlichten.

| Ordner | Version | Wofür | Kann weg, sobald |
|---|---|---|---|
| [`femtovg/`](#femtovg) | 0.28.0 | schneller Start | Slint ein neueres FemtoVG nutzt |
| [`hayro/`](#hayro) | 0.10.0 | Text unter Markierungen aus anderen Programmen | hayro das selbst richtig zeichnet |

Beide stehen unter MIT oder Apache 2.0, die Lizenztexte und die Autorenangaben liegen unverändert dabei. `.gitattributes` hält die Zeilenenden so, wie sie veröffentlicht sind. `cargo fmt` und clippy lassen den Ordner in Ruhe.

## FemtoVG

`femtovg/` ist der Quelltext von [FemtoVG](https://github.com/femtovg/femtovg) 0.28.0, der Zeichenbibliothek unter Slint, mit vier Änderungen.

**Warum:** Slint 1.19.1 verlangt FemtoVG 0.28. Diese Version übersetzt beim Start 27 Shader-Programme und lädt für jedes neue Bild erst Nullen und danach die Pixel hoch. Beides ist bei FemtoVG inzwischen behoben, aber in keiner Version, die Slint 1.19.1 nutzen kann. Messwerte: [docs/schneller-start.md](../docs/schneller-start.md)

### Änderungen

Alle vier sind unveränderte Übernahmen aus FemtoVG, jede ist hier ein eigener Commit.

| Commit bei FemtoVG | Inhalt | veröffentlicht in |
|---|---|---|
| `5b8a640` | Texturen gleich mit ihren Pixeln anlegen | 0.29.0 |
| `c56d160` | dazu: nur Bilder in voller Größe, Zeilenabstand richtig beachten | 0.29.0 |
| `de7f687` | Shader-Programme erst beim ersten Gebrauch bauen | noch nicht |
| `d17b178` | dazu: Zeichenbefehle auslassen, deren Programm sich nicht bauen lässt | noch nicht |

Dazu kommt ein Abschnitt `[lints.rust]` in der `Cargo.toml`: Er schaltet zwei Warnungen ab, die cargo nur bei Crates aus der Registry von selbst verschweigt.

Weggelassen sind nur Dateien, die zum Bauen nicht nötig sind: `tests/`, `book/`, `.github/`, `.gitignore`, `Cargo.lock` und `Cargo.toml.orig`.

### Mit dem Original vergleichen

Der erste Commit unter `vendor/femtovg` enthält den unveränderten Stand:

```powershell
git diff $(git log --diff-filter=A --format=%h -- vendor/femtovg/Cargo.toml) -- vendor/femtovg
```

Das Original liegt nach `cargo fetch` in einem anderen Projekt mit FemtoVG 0.28.0 auch unter `~/.cargo/registry/src/`. Das Crate hat die SHA-256-Prüfsumme `bdd6dfbb6f827356c8a284b9b7ab83828d6d630fe5457aa59f56092ee49f407a`.

### Etwas ändern

- Zuerst nachsehen, ob FemtoVG es schon gelöst hat, und dann dessen Commit übernehmen: `git diff <commit>^ <commit> -- src` im Repository von FemtoVG, hier mit `git apply --directory=vendor/femtovg` anwenden.
- Eine Änderung je Commit, dazu eine Zeile in der Tabelle oben.
- FemtoVG hat eine eigene `rustfmt.toml` mit 120 Zeichen je Zeile.

### Wann die Kopie weg kann

Sobald Slint ein FemtoVG mit allen vier Commits nutzt. Das ist frühestens die erste Version nach 0.29.1; ob sie dabei sind, steht im `CHANGELOG.md` von FemtoVG („`OpenGl::new` builds 3 shader programs instead of 27“). Slint 1.20 mit FemtoVG 0.29.1 reicht noch nicht.

Dann den Ordner `femtovg` und seine Zeilen in `[patch.crates-io]` und `.gitattributes` löschen. `crates/blatt-app/src/driver.rs` bleibt: Auch das neue FemtoVG meldet Shaderfehler nur über `log`.

## hayro

`hayro/` ist der Quelltext von [hayro](https://github.com/LaurenzV/hayro) 0.10.0, das die Seiten zeichnet, mit einer Änderung.

**Warum:** Textmarker aus anderen Programmen können in einer Transparenzgruppe stecken. hayro 0.10.0 rechnet jede Gruppe für sich allein. Die Farbe wird dann mit nichts multipliziert statt mit der Seite, und die Markierung verdeckt den Text. Eine Lösung ohne Kopie gibt es nicht: Blatt übergibt hayro nur die Seite, und was dazwischen geschieht, ist von außen nicht zu erreichen.

### Die Änderung

Sie ist eigener Code, kein Commit aus hayro, und steht in `push_transparency_group` in `src/mask.rs`. Eine Gruppe bekommt nur noch dann eine eigene Ebene, wenn sie eine braucht:

- Sie ist isoliert (`/I`) oder eine Knockout-Gruppe (`/K`).
- Sie hat eine Deckkraft unter 1, eine weiche Maske oder mischt anders als `Normal`.
- Sie steckt direkt in einer Knockout-Gruppe. Dort darf sie nicht mit dem mischen, was in dieser Gruppe vor ihr kommt.

Alle anderen haben laut PDF-Standard keine eigene Wirkung, und hayro zeichnet ihren Inhalt direkt. Das gilt auch für Gruppen ineinander, in Mustern, in weichen Masken und in Type-3-Schriften. Die Seite selbst bleibt dabei eine Ebene für sich, wie der Standard es verlangt: Gemischt wird nur mit dem, was auf ihr steht, nicht mit dem weißen Papier.

Geändert ist nur `hayro`, nicht `hayro-interpret`. Die Textsuche nutzt nur das zweite und ist deshalb nicht betroffen.

Die zwei geänderten Dateien sagen das in ihrer ersten Zeile, wie es Apache 2.0 verlangt. Weggelassen sind `examples/`, `Cargo.lock`, `Cargo.toml.orig` und `.cargo_vcs_info.json`.

### Was hayro weiter anders zeichnet

- **Gruppen, die ihre Ebene behalten, aber nicht isoliert sind,** also mit Deckkraft unter 1, Maske, anderer Mischung oder Knockout. Was in ihnen multipliziert, trifft weiter auf nichts. Bei halber Deckkraft sieht schwarzer Text darunter braun aus statt schwarz, der PDF-Leser von Windows zeichnet ihn genauso. In einer Knockout-Gruppe ist er verdeckt, Windows zeigt ihn. Richtig ginge es nur, wenn eine Ebene mit dem Hintergrund beginnen könnte und er am Ende wieder herausgerechnet würde. Das kann vello_cpu 0.4 nicht.
- **Knockout** fehlt ganz, auch für die Gruppe einer Seite.
- **Isolierte Gruppen** mischen mit nichts außerhalb. Ein Textmarker in einer solchen Gruppe verdeckt den Text, und das verlangt der Standard. Der PDF-Leser von Windows lässt ihn trotzdem durchscheinen.

### Geprüft

Am 1. Januar 2027, mit allen 5.581 Seiten der 96 lesbaren Testdateien, vorher und nachher Pixel für Pixel verglichen:

| Dateien | Was sich ändert | Verglichen mit dem PDF-Leser von Windows |
|---|---|---|
| `pdfjs-nonisolated_blend_smask` | Der verdeckte Text ist zu sehen | besser, sieht jetzt so aus wie dort |
| `commons-napanee-express-1890`, 20 Seiten | je Seite eine Pixelspalte in einem Scan | auf allen 20 Seiten näher dran |
| `pdfjs-TAMReview`, 2 Seiten | je drei Pixelspalten in einem kleinen Bild | gleich weit weg |
| 440 Seiten in 15 Dateien | höchstens 2 von 255 Stufen | nicht zu sehen |

Die Pixelspalten sind Rundung, kein Inhalt: vello_cpu zählt beim Abtasten eines Bildes Spalte für Spalte hoch, und je nach Anfang fällt eine, die genau zwischen zwei Bildpixeln liegt, auf das eine oder das andere. Auch ohne die Änderung kippen auf den Zeitungsseiten dieselben Pixel, wenn die Seite um 0,0001 Pixel verschoben ist. Bei Zoom 1 und 2,5 ist das Ergebnis dasselbe, nur trifft die Rundung zum Teil andere Dateien. Die Testdateien mit Knockout-Gruppen sind unverändert.

**Tempo:** Zwölf Seiten mit und ohne Gruppen brauchen zum Zeichnen zwischen 5 % weniger und 1 % mehr Zeit, im Median aus 20 bis 60 Läufen im Wechsel. Eine Markierung in einer Gruppe kostet so viel wie eine ohne. Die erste Seite ist beim Start nach 138 statt 137 ms scharf (`irs-p17-2023`) und nach 137 ms wie vorher (`pdfjs-tracemonkey`), je 20 Starts. Der Speicher ist gleich.

### Mit dem Original vergleichen

Der erste Commit unter `vendor/hayro` enthält den unveränderten Stand:

```powershell
git diff $(git log --diff-filter=A --format=%h -- vendor/hayro/Cargo.toml) -- vendor/hayro
```

Das Crate hat die SHA-256-Prüfsumme `6bedb47ffdb2c83fcd15defb207cec51560fdc3bb00a69b971d367bb0756a4c5`.

### Wann die Kopie weg kann

Sobald eine veröffentlichte Version von hayro nicht isolierte Gruppen richtig zeichnet. Daran arbeitet PR #1395. Ob es so weit ist, sagt `crates/blatt-render-hayro/tests/groups.rs`: Bestehen die Tests ohne die Kopie, den Ordner `hayro` und seine Zeilen in `[patch.crates-io]` und `.gitattributes` löschen.

Kann die neue Version es noch nicht, kommt sie unverändert an die Stelle der alten, als eigener Commit, und die Änderung an `src/lib.rs` und `src/mask.rs` noch einmal darauf. Die Versionen von hayro und `hayro-interpret` müssen zusammenpassen.

Ist das auch bei FemtoVG erledigt, fallen der ganze Ordner `vendor` und `"vendor"` unter `exclude` in `Cargo.toml` weg.
