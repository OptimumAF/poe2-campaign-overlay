# Third-party notices

| Material | Source and terms | Distributed here |
| --- | --- | --- |
| Campaign guide references and route | [Lailloken/Exile-UI v1.66.4 at 9fe2da2](https://github.com/Lailloken/Exile-UI/tree/9fe2da26020e78b037664b89aa0c32963ebaa95a) and its MIT-licensed upstream [HeartofPhos/exile-leveling](https://github.com/HeartofPhos/exile-leveling/tree/d6951db0ca9463e42074e1e05e9ffde3d42d1604). | Rewritten guide text and route information. Upstream MIT notices are retained under `licenses/`. |
| Grinding Gear Games | [Path of Exile developer guidelines](https://www.pathofexile.com/developer/docs). | Game and quest names identify locations and concepts. There is no game art, logo, font, audio, shipped game-data extract, or executable in the package. |
| Path of Building Community for PoE 2 | [Upstream terms](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/blob/dev/LICENSE.md). The overlay reads a user's local compatible build and optional data from their own PoB2 installation. | Original import/export code and synthetic tests. The distribution contains no PoB program, passive-tree data, assets, or user export. |
| Rust crates | Exact versions in [Cargo.lock](Cargo.lock). | The Windows build includes compiled Rust dependencies. The Windows downloads carry `THIRD-PARTY-NOTICES.txt` with their package sources and license notice texts. |
| Rust standard library | [Rust 1.93.1 copyright and licensing](https://github.com/rust-lang/rust/blob/1.93.1/COPYRIGHT). | The compiled binary includes Rust standard-library code. Rust's copyright and license texts are retained under `licenses/`. |
| Microsoft compiler runtime | [Visual Studio distributable code terms](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution). | The x64 program uses the compiler runtime in linked object-code form. The distribution contains no Visual Studio tools, redist installer, or separately bundled Microsoft DLL. |
| Inno Setup 6.7.3 | [Inno Setup license](https://github.com/jrsoftware/issrc/blob/is-6_7_3/license.txt) and [vendor licensing information for commercial use](https://jrsoftware.org/inno-setup/purchase). | The free community release includes the generated setup and uninstall runtime. The compiler stays in the build environment. |

Microsoft Windows system APIs and optional Windows OCR language data are supplied by Windows. The overlay's package contains no OCR model.
