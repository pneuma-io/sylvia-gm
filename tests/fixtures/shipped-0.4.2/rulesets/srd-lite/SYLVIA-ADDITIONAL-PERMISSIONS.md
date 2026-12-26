# Sylvia GM: additional permission under GNU AGPL version 3, section 7

Copyright (C) 2026 Daniel Young. Published under the Pneuma IO brand.

Sylvia GM is licensed under the GNU Affero General Public License version 3 only
([LICENSE](LICENSE)). The Licensor named in [LICENSING-STATUS.md](LICENSING-STATUS.md) adds the
following permission under section 7 of that licence, for the code the Licensor licenses under it.

## Additional permission

If you modify Sylvia GM, or any covered work, by linking or combining it with the Intel libraries
listed below (or a modified version of those libraries), containing parts covered by the terms of
the Intel Simplified Software License or the Intel End User License Agreement for Developer
Tools, the licensors of Sylvia GM grant you additional permission to convey the resulting work.

## The libraries it covers

- **Intel oneMKL** (Intel oneAPI Math Kernel Library), under the Intel Simplified Software
  License, as statically linked into CTranslate2's `ctranslate2.dll`.
- **The Intel OpenMP runtime** (`libiomp5md.dll`, from intel-openmp), under the Intel End User
  License Agreement for Developer Tools.

Sylvia GM's Windows dictation loads them into the Sylvia GM process. In this release they are
exactly these two files, in the installed `resources\native` folder:

| File | SHA-256 | Contains |
|---|---|---|
| `ctranslate2.dll` | `ca1127837d032bf8217d0cbcd68e8cef1f93bda3111eff00ced98795d9e51160` | CTranslate2 4.8.3 (MIT), with Intel oneMKL 2025.3 and oneDNN 3.1.1 (Apache-2.0) linked statically |
| `libiomp5md.dll` | `982233366b0afcda1e0f55a0b134097e35b779613f54ddb69e685e6cd06b755f` | Intel OpenMP runtime 2025.3.0 |

A later Sylvia GM release that ships these libraries lists its own files in its copy of this
document.

## Notes

- This permission adds to the AGPL and takes nothing away from it. As section 7 allows, anyone
  conveying a copy may remove it from their copy or any part of it.
- The Intel libraries remain under their own licences, which `dependency-notices.txt` carries in
  full. This permission covers Sylvia GM's code, not theirs.
- Until Sylvia GM 0.4.2, a document of this name held the "Sylvia Additional Permissions"
  (version 2026-10-16, revision 3) to the PolyForm Noncommercial License 1.0.0. They are retired
  for new versions; the copies released with them keep them. See
  [LICENSING-STATUS.md](LICENSING-STATUS.md).
