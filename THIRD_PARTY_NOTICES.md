# Componentes de terceiros

O Better Notepad inclui no `.exe` o código abaixo. Cada componente segue sob a sua própria licença.

| Componente | Uso | Licença |
|---|---|---|
| [Scintilla](https://scintilla.org) 5.7.0 | Editor de texto | Licença do Scintilla (permissiva, no estilo da Historical Permission Notice), em [third_party/scintilla/License.txt](third_party/scintilla/License.txt) |
| [SQLite](https://sqlite.org), via `libsqlite3-sys` | Banco das abas e rascunhos | Domínio público |
| [rusqlite](https://github.com/rusqlite/rusqlite), `libsqlite3-sys` | Acesso ao SQLite | MIT |
| [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) | Leitura do Markdown | MIT |
| [windows-sys](https://github.com/microsoft/windows-rs), `windows-link` | Funções do Windows | MIT ou Apache-2.0 |
| `bitflags`, `hashbrown`, `smallvec`, `unicase`, `memchr`, `fallible-iterator`, `fallible-streaming-iterator` e outras dependências do Rust | Bibliotecas de apoio | MIT ou Apache-2.0 (ver `Cargo.lock`) |

## Licença do Scintilla

```
License for Lexilla, Scintilla, and SciTE

Copyright 1998-2021 by Neil Hodgson <neilh@scintilla.org>

All Rights Reserved

Permission to use, copy, modify, and distribute this software and its
documentation for any purpose and without fee is hereby granted,
provided that the above copyright notice appear in all copies and that
both that copyright notice and this permission notice appear in
supporting documentation.

NEIL HODGSON DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS
SOFTWARE, INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
AND FITNESS, IN NO EVENT SHALL NEIL HODGSON BE LIABLE FOR ANY
SPECIAL, INDIRECT OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE
OR PERFORMANCE OF THIS SOFTWARE.
```
