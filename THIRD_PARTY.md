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
| [Catppuccin](https://github.com/catppuccin/catppuccin), [Dracula](https://github.com/dracula/dracula-theme), [Gruvbox](https://github.com/morhetz/gruvbox), [Nord](https://github.com/nordtheme/nord), [Rosé Pine](https://github.com/rose-pine/rose-pine-theme), [Solarized](https://github.com/altercation/solarized), [Tokyo Night](https://github.com/tokyo-night/tokyo-night-vscode-theme) | Colours of the themes with these names. Some are lighter or darker than in the original, so that texts are easier to read | MIT, [text](crates/ripgrip-app/assets/themes/Themes-LICENSE.txt) |
| [GPUI and GPUI Kit](https://github.com/longbridge/gpui-kit) | Window, text, editor and table controls | Apache-2.0 |
| [Natural Earth](https://www.naturalearthdata.com) | Coasts, borders and cities of the map view, in `world.bin` | Public domain |
| [SQLite](https://sqlite.org), through `libsqlite3-sys` | Reading and writing SQLite files | Public domain |
| [DuckDB](https://duckdb.org), through `libduckdb-sys` | Reading and writing DuckDB files, and reading Parquet, CSV and JSON files with SQL | MIT, with libraries under other licences, [text](packaging/DuckDB-LICENSE.txt) |
| [Rust standard library](https://github.com/rust-lang/rust) | Part of every Rust program | MIT or Apache-2.0 |
| [AppImage runtime](https://github.com/AppImage/type2-runtime) | Starts the AppImage. Only in that package | MIT, with parts under other licences |
| System libraries of Ubuntu, such as OpenSSL and libxkbcommon | Only in the AppImage | Texts in its folder `usr/share/doc` |

The names and logos of PostgreSQL, CockroachDB, Amazon Redshift, MySQL, MariaDB, SQLite, DuckDB, ClickHouse,
Redis, Amazon DynamoDB, Microsoft SQL Server, MongoDB and Oracle are trademarks of their owners. They only say which
database a data source is.
None of the owners has a part in this app or recommends it.

Until December 2026, `theme.rs` had colour values from
[openidea](https://github.com/l0ng-ai/openidea), Copyright 2026 OpenIDEA contributors, Apache-2.0.
They are still in the history of this repository.

No code was copied from openidea. No code, icons or other assets were copied from
DataGrip: only its shipped feature declarations were read, to list its features.
