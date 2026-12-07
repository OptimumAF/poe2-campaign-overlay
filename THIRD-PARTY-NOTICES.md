# Third-party notices

| Material | Source and terms | Distributed here |
| --- | --- | --- |
| Campaign guide references and route | [Lailloken/Exile-UI v1.66.4 at 9fe2da2](https://github.com/Lailloken/Exile-UI/tree/9fe2da26020e78b037664b89aa0c32963ebaa95a) and its MIT-licensed upstream [HeartofPhos/exile-leveling](https://github.com/HeartofPhos/exile-leveling/tree/d6951db0ca9463e42074e1e05e9ffde3d42d1604). | Rewritten guide text and route information. Upstream MIT notices are retained under `licenses/`. |
| Grinding Gear Games | [Path of Exile developer guidelines](https://www.pathofexile.com/developer/docs). | Game and quest names identify locations and concepts. There is no game art, logo, font, audio, shipped game-data extract, or executable in the package. |
| Path of Building Community for PoE 2 | [Upstream terms](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/blob/dev/LICENSE.md). The overlay reads a user's local compatible build and optional data from their own PoB2 installation. | Original import/export code and synthetic tests. The distribution contains no PoB program, passive-tree data, assets, or user export. |
| Smart Rolling starter catalog | Overlay-authored rules for common English stats and item properties. | The binary embeds the starter rules. A complete upstream item catalog requires verified redistribution rights and source-specific notices before it is included. |
| Rust crates | Exact versions in [Cargo.lock](Cargo.lock). | The Windows build includes compiled Rust dependencies. The Windows downloads carry `THIRD-PARTY-NOTICES.txt` with their package sources and license notice texts. |
| Rust standard library | [Rust 1.93.1 copyright and licensing](https://github.com/rust-lang/rust/blob/1.93.1/COPYRIGHT). | The compiled binary includes Rust standard-library code. Rust's copyright and license texts are retained under `licenses/`. |
| Microsoft compiler runtime | [Visual Studio distributable code terms](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution). | The x64 program uses the compiler runtime in linked object-code form. The distribution contains no Visual Studio tools, redist installer, or separately bundled Microsoft DLL. |
| Inno Setup 6.7.3 | [Inno Setup license](https://github.com/jrsoftware/issrc/blob/is-6_7_3/license.txt) and [vendor licensing information for commercial use](https://jrsoftware.org/inno-setup/purchase). | The free community release includes the generated setup and uninstall runtime. The compiler stays in the build environment. |

Microsoft Windows system APIs and optional Windows OCR language data are supplied by Windows. The overlay's package contains no OCR model.

## Smart Rolling catalog sources

The embedded catalog contains overlay-authored starter rules. The sources below were reviewed as candidates for a patch-specific catalog. Their item data is absent from the package.

| Candidate | Coverage and rights |
| --- | --- |
| [Grinding Gear Games developer exports](https://www.pathofexile.com/developer/docs/data) | The public PoE 2 exports list passive trees. The documented APIs do not expose a complete catalog of item modifiers, bases and uniques. [Terms of Use](https://www.pathofexile.com/legal/terms-of-use-and-privacy-policy) |
| [ExileData](https://docs.exiledata.dev/downloads) | The 0.5.5.10 manifest lists base items, mods, stat descriptions and unique names. Its downloads guide suggests bundling, while its ownership statement attributes the underlying names and data to GGG. [Data ownership](https://docs.exiledata.dev/sources#game-data-ownership) |
| [poe2.re](https://github.com/veiset/poe.re#generated-data) | Publishes versioned item and modifier data. Its separate data terms allow certain small-tool uses and reserve game text to Grinding Gear Games. Confirm coverage of uniques and permission for public source and Windows bundles before integration. [Data terms](https://github.com/veiset/poe.re/blob/master/DATA-LICENSE.md) |
| [RePoE](https://github.com/repoe-fork/repoe/blob/master/LICENSE.md) and [Renly’s Tools](https://github.com/ransagy/poe-regex/blob/main/NOTICE) | RePoE reserves the generated game data to GGG. Renly’s derived catalogs retain that reservation and omit unique names and unique-only modifiers. [Catalog coverage](https://github.com/ransagy/poe-regex/blob/main/docs/PROVENANCE.md) |
| [Path of Building Community for PoE 2](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/blob/dev/LICENSE.md) | The project has an MIT software license. Generated modifier files separately credit Grinding Gear Games for the item data. [Generated modifier file](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/blob/dev/src/Data/ModItem.lua) |

For a bundled release, ask Grinding Gear Games which source it permits us to use for English item-class and base names, unique names, modifier text, and numeric ranges. Confirm whether we may normalize that data into JSON and distribute it with the public repository and Windows installer and portable ZIP. Record the data version, attribution, and any redistribution conditions separately from the overlay’s MIT source license. If a community export is used, retain its applicable notices and confirm any separate conditions with its maintainer.