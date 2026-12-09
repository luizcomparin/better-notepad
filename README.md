# Better Notepad

Substituto leve do Bloco de Notas. Rust + Win32 nativo (RichEdit em modo texto puro).

- `src/document.rs`: núcleo portátil (codificações, quebras de linha, leitura e gravação).
- `src/store.rs`: banco SQLite (configurações, abas e rascunhos), em `%LOCALAPPDATA%\BetterNotepad`.
- `src/win.rs` e `src/win/`: interface do Windows.

Metas: abrir em menos de 50 ms, menos de 20 MB de RAM, `.exe` único de até 3 MB.

## Etapas

1. Base: janela, menus, abrir e salvar, codificações e quebras de linha.
2. Paridade: localizar/substituir, ir para linha, zoom, fonte, impressão, tema escuro.
3. Abas e sessão, com SQLite embutido (rascunhos, sessão, configurações). Os `.txt` continuam arquivos normais.
4. Modificações próprias; Linux e Mac.

## Comandos

    cargo test
    cargo build --release
