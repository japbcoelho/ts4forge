# Notice

ts4forge is a Rust port of the Sim assembly logic of [TS4SimRipper](https://github.com/CmarNYC-Tools/TS4SimRipper) by CmarNYC (Classic branch, commit `862a32949e5156b371e2d2f83de4e37e0bb1afcc`), released under the GNU General Public License v3.0. The package reading, CAS part and modifier parsing, morphing, skin and pelt blending, and mesh assembly follow its C# code; source comments name the file each part follows.

The build data that `cargo xtask fetch-data` downloads (base body meshes, skin images, skeletons and `CASModifierTuning.package`) is distributed by TS4SimRipper at that commit, under the same license.

The Sims 4 and its content belong to Electronic Arts. ts4forge contains no game files and reads them from your own installation. This project is not affiliated with or endorsed by Electronic Arts.
