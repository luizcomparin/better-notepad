# Better Notepad

Substituto leve do Bloco de Notas para Windows 11 (64 bits; deve funcionar no Windows 10, mas não foi testado nele). Abre rápido, usa pouca memória e acrescenta o que faltava:

- **Abas**, que podem ser agrupadas e passadas de uma janela para outra, e **rascunhos que voltam** ao reabrir: o texto é guardado sozinho, mesmo sem salvar.
- **Atalhos de edição do VS Code**: vários cursores, mover e duplicar linhas, Ctrl+D.
- **Markdown** com cores, visão formatada (Ctrl+Shift+V) e barra de formatação.
- **Imagens no texto**: arraste ou cole uma imagem e ela vira um selo que abre a imagem.
- **Barra lateral** com arquivos favoritos e pastas fixadas, navegáveis em árvore.
- **Sumário** à direita (Ctrl+Shift+O): os títulos (`#`, `##`...) do arquivo, em qualquer tipo de texto, para pular entre as seções.
- Números de linha, localizar e substituir com contador ("3 de 12"), tema claro e escuro (também nos diálogos), impressão e as codificações do Bloco de Notas.

A interface é em português.

![Better Notepad com abas em grupos, um arquivo Markdown e a barra lateral](site/screenshot.png)

## Instalar

Página do app: **https://luizcomparin.github.io/better-notepad/**

1. Baixe o `BetterNotepad-Setup.exe` da [última versão](https://github.com/luizcomparin/better-notepad/releases/latest).
2. Execute-o. Ele instala só para o seu usuário e não pede senha de administrador.
3. O Windows pode mostrar **"O Windows protegeu o computador"**, porque o instalador não tem assinatura digital paga. Clique em **Mais informações > Executar assim mesmo**.

Para abrir `.txt` com ele por padrão: clique com o botão direito num `.txt` > **Abrir com > Escolher outro aplicativo > Better Notepad > Sempre**. Também funciona em Configurações > Aplicativos > Aplicativos padrão > Better Notepad.

Quando houver versão nova, aparece "Nova versão" no canto direito da barra de menus. Para atualizar, rode o instalador da versão nova, mesmo com o app aberto. Para desinstalar, use Configurações > Aplicativos > Aplicativos instalados.

## Privacidade

O app não coleta dados. O único acesso à internet é uma consulta por dia à página de versões do GitHub, para avisar quando há versão nova; ela pode ser desligada em Ajuda > Avisar sobre novas versões. Nada é baixado sozinho. As abas e os rascunhos ficam em `%LOCALAPPDATA%\BetterNotepad`, sem criptografia, e continuam lá depois de desinstalar.

## Compilar do código

Exige o [Rust](https://rustup.rs) e o Build Tools da Microsoft (com o componente de C++ e o SDK do Windows).

    cargo build --release

Isso gera `target/release/better-notepad.exe`, que roda direto, sem instalar. Para gerar o instalador e instalar, também é preciso o [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`):

    powershell -ExecutionPolicy Bypass -File instalar.ps1

A documentação de desenvolvimento está em [docs/](docs/README.md).

## Licença

[MIT](LICENSE). Inclui o [Scintilla](https://scintilla.org) e outros componentes, sob as próprias licenças: ver [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
