# Third-party notices

PSP-Manager is licensed under GPL-3.0-or-later (see [LICENSE](LICENSE)). It also contains, or is built with, the
work of others under their own licences, listed here.

## xdelta3

`src-tauri/src/patch/djw.rs` and `src-tauri/src/patch/fgk.rs` unpack the two ways xdelta3 can
pack a patch. They follow xdelta3's decoders (`xdelta3-djw.h` and `xdelta3-fgk.h`) step by step,
rewritten in Rust; changed from the original: every step that xdelta3 leaves to assertions is
checked, so that a damaged patch is reported as an error, and the tree of `fgk` uses node
numbers in place of pointers.

xdelta3 is Copyright Joshua P. MacDonald, licensed under the Apache License, Version 2.0
([licenses/Apache-2.0.txt](licenses/Apache-2.0.txt)). <https://github.com/jmacd/xdelta>

## Libraries in the program

| Library | What it does here | Licence |
|---|---|---|
| [sevenz-rust2](https://crates.io/crates/sevenz-rust2) | Reads 7z archives | Apache-2.0 ([licenses/Apache-2.0.txt](licenses/Apache-2.0.txt)) |
| [lzma-rust2](https://crates.io/crates/lzma-rust2) | LZMA and LZMA2, for 7z and xdelta | Apache-2.0 ([licenses/Apache-2.0.txt](licenses/Apache-2.0.txt)) |
| [ppmd-rust](https://crates.io/crates/ppmd-rust) | PPMd, for 7z | CC0-1.0 or MIT-0 |
| [bzip2](https://crates.io/crates/bzip2) | bzip2, for 7z | MIT or Apache-2.0 |
| [libbz2-rs-sys](https://crates.io/crates/libbz2-rs-sys) | bzip2, for 7z | bzip2 licence ([licenses/bzip2.txt](licenses/bzip2.txt)) |

The other libraries the program is built with (Tauri and those it needs, `zip` and others)
are under the MIT or Apache-2.0 licences; `src-tauri/Cargo.lock` lists them all.
