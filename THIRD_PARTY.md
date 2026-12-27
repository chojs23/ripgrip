# Third-party material

The licences of all Rust libraries in the app are in
[licenses.html](packaging/licenses.html), which `packaging/licenses.sh` makes. Every package
of the app contains it, together with this file.

| Material | Used for | Licence |
| --- | --- | --- |
| [Inter](https://github.com/rsms/inter) | Interface font | SIL OFL 1.1, [text](crates/ripgrip-app/assets/fonts/Inter-LICENSE.txt) |
| [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) | Code and data font | SIL OFL 1.1, [text](crates/ripgrip-app/assets/fonts/JetBrainsMono-LICENSE.txt) |
| [Lucide](https://lucide.dev), through `gpui-kit-assets` | Icons | ISC and MIT, text in `licenses.html` |
| [Devicon](https://github.com/devicons/devicon) | Logos of the databases in the explorer | MIT, [text](crates/ripgrip-app/assets/logos/Devicon-LICENSE.txt) |
| [Simple Icons](https://github.com/simple-icons/simple-icons) | Logo of CockroachDB in the explorer | CC0 1.0 |
| [GPUI and GPUI Kit](https://github.com/longbridge/gpui-kit) | Window, text, editor and table controls | Apache-2.0 |
| [Natural Earth](https://www.naturalearthdata.com) | Coasts, borders and cities of the map view, in `world.bin` | Public domain |
| [SQLite](https://sqlite.org), through `libsqlite3-sys` | Reading and writing SQLite files | Public domain |
| [Rust standard library](https://github.com/rust-lang/rust) | Part of every Rust program | MIT or Apache-2.0 |
| [AppImage runtime](https://github.com/AppImage/type2-runtime) | Starts the AppImage. Only in that package | MIT, with parts under other licences |
| System libraries of Ubuntu, such as OpenSSL and libxkbcommon | Only in the AppImage | Texts in its folder `usr/share/doc` |
| [openidea](https://github.com/l0ng-ai/openidea) | Colour values and sizes of the Islands themes, in `theme.rs` | Apache-2.0 |

The names and logos of PostgreSQL, CockroachDB, Amazon Redshift, MySQL, MariaDB, SQLite, Redis, Amazon DynamoDB,
Microsoft SQL Server and MongoDB are trademarks of their owners. They only say which database a data source is.
None of the owners has a part in this app or recommends it.

openidea is Copyright 2026 OpenIDEA contributors. As its notice says, it includes parts of
the [IntelliJ Platform](https://github.com/JetBrains/intellij-community), Copyright 2000-2026
JetBrains s.r.o. and contributors, also under Apache-2.0.

No code was copied from openidea. No code, icons or other assets were copied from
DataGrip: only its shipped feature declarations were read, to list its features.
