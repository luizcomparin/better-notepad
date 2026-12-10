# Como contribuir

Obrigado pelo interesse! O projeto é pequeno e mantido por uma pessoa, então combine antes:

- **Achou um problema ou tem uma ideia?** Abra uma [issue](https://github.com/luizcomparin/better-notepad/issues/new/choose).
- **Quer mandar código?** Abra uma issue primeiro, para combinar se e como a mudança entra. A leveza do app é a prioridade e decide os empates: abertura rápida, pouca memória e um `.exe` pequeno.

## Para mexer no código

1. Leia o [docs/README.md](docs/README.md): mapa do código, onde mexer e comandos.
2. Antes de enviar, rode `cargo test` e `cargo clippy --all-targets -- -D warnings` (o CI roda os dois).
3. Atualize a documentação em `docs/` junto com o código. Uma mudança só está pronta quando a documentação descreve o novo estado.

Interface, comentários, commits e documentação são em português; nomes no código, em inglês.

Ao contribuir, você concorda em licenciar sua contribuição sob a [licença MIT](LICENSE) do projeto.
