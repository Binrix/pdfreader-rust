# Eigene Kopie von FemtoVG

`femtovg/` ist der Quelltext von [FemtoVG](https://github.com/femtovg/femtovg) 0.28.0, der Zeichenbibliothek unter Slint, mit vier Änderungen. `[patch.crates-io]` in der obersten `Cargo.toml` setzt ihn an die Stelle des veröffentlichten Crates. FemtoVG steht unter MIT oder Apache 2.0, die Lizenztexte und die Autorenangaben liegen unverändert dabei.

**Warum:** Slint 1.19.1 verlangt FemtoVG 0.28. Diese Version übersetzt beim Start 27 Shader-Programme und lädt für jedes neue Bild erst Nullen und danach die Pixel hoch. Beides ist bei FemtoVG inzwischen behoben, aber in keiner Version, die Slint 1.19.1 nutzen kann. Messwerte: [docs/schneller-start.md](../docs/schneller-start.md)

## Änderungen

Alle vier sind unveränderte Übernahmen aus FemtoVG, jede ist hier ein eigener Commit.

| Commit bei FemtoVG | Inhalt | veröffentlicht in |
|---|---|---|
| `5b8a640` | Texturen gleich mit ihren Pixeln anlegen | 0.29.0 |
| `c56d160` | dazu: nur Bilder in voller Größe, Zeilenabstand richtig beachten | 0.29.0 |
| `de7f687` | Shader-Programme erst beim ersten Gebrauch bauen | noch nicht |
| `d17b178` | dazu: Zeichenbefehle auslassen, deren Programm sich nicht bauen lässt | noch nicht |

Dazu kommt ein Abschnitt `[lints.rust]` in der `Cargo.toml`: Er schaltet zwei Warnungen ab, die cargo nur bei Crates aus der Registry von selbst verschweigt.

Weggelassen sind nur Dateien, die zum Bauen nicht nötig sind: `tests/`, `book/`, `.github/`, `.gitignore`, `Cargo.lock` und `Cargo.toml.orig`.

## Mit dem Original vergleichen

Der erste Commit unter `vendor/femtovg` enthält den unveränderten Stand:

```powershell
git diff $(git log --diff-filter=A --format=%h -- vendor/femtovg/Cargo.toml) -- vendor/femtovg
```

Das Original liegt nach `cargo fetch` in einem anderen Projekt mit FemtoVG 0.28.0 auch unter `~/.cargo/registry/src/`. Das Crate hat die SHA-256-Prüfsumme `bdd6dfbb6f827356c8a284b9b7ab83828d6d630fe5457aa59f56092ee49f407a`. `.gitattributes` hält die Zeilenenden so, wie sie veröffentlicht sind.

## Etwas ändern

- Zuerst nachsehen, ob FemtoVG es schon gelöst hat, und dann dessen Commit übernehmen: `git diff <commit>^ <commit> -- src` im Repository von FemtoVG, hier mit `git apply --directory=vendor/femtovg` anwenden.
- Eine Änderung je Commit, dazu eine Zeile in der Tabelle oben.
- `cargo fmt` und clippy lassen den Ordner in Ruhe. FemtoVG hat eine eigene `rustfmt.toml` mit 120 Zeichen je Zeile.

## Wann die Kopie weg kann

Sobald Slint ein FemtoVG mit allen vier Commits nutzt. Das ist frühestens die erste Version nach 0.29.1; ob sie dabei sind, steht im `CHANGELOG.md` von FemtoVG („`OpenGl::new` builds 3 shader programs instead of 27“). Slint 1.20 mit FemtoVG 0.29.1 reicht noch nicht.

Dann den Ordner `vendor`, den Abschnitt `[patch.crates-io]`, `"vendor"` unter `exclude` in `Cargo.toml` und die Zeile in `.gitattributes` löschen. `crates/blatt-app/src/driver.rs` bleibt: Auch das neue FemtoVG meldet Shaderfehler nur über `log`.
