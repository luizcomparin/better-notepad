"""Monta os arquivos de exemplo e o banco de teste de uma cena das capturas da página.

uso: python -I cena.py <cena> <pasta dos dados> <pasta dos arquivos>
"""
import os
import sqlite3
import sys

cena, dados, raiz = sys.argv[1:4]
os.makedirs(dados, exist_ok=True)


def escrever(rel, texto):
    caminho = os.path.join(raiz, rel)
    os.makedirs(os.path.dirname(caminho), exist_ok=True)
    with open(caminho, "w", encoding="utf-8", newline="\r\n") as f:
        f.write(texto)
    return caminho


db = sqlite3.connect(os.path.join(dados, "data.db"))
db.executescript("""
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE windows (id INTEGER PRIMARY KEY AUTOINCREMENT);
CREATE TABLE tabs (id INTEGER PRIMARY KEY, window INTEGER NOT NULL, position INTEGER NOT NULL DEFAULT 0,
  active INTEGER NOT NULL DEFAULT 0, caret INTEGER NOT NULL DEFAULT 0, path TEXT, encoding INTEGER NOT NULL,
  eol INTEGER NOT NULL, mixed_eol INTEGER NOT NULL, modified_at INTEGER, size INTEGER, content TEXT,
  preview INTEGER NOT NULL DEFAULT 0, markdown INTEGER NOT NULL DEFAULT 0, group_id INTEGER);
CREATE TABLE groups (id INTEGER PRIMARY KEY, window INTEGER NOT NULL, name TEXT NOT NULL, color INTEGER NOT NULL,
  collapsed INTEGER NOT NULL, favorite INTEGER NOT NULL DEFAULT 0, listed INTEGER NOT NULL DEFAULT 0,
  sidebar_order TEXT NOT NULL DEFAULT '', sidebar_rank INTEGER NOT NULL DEFAULT 0);
INSERT INTO windows (id) VALUES (1);
""")


def configurar(**valores):
    for chave, valor in valores.items():
        db.execute("INSERT INTO settings VALUES (?, ?)", (chave, str(valor)))


def abas(lista, ativa):
    """lista: (caminho, grupo ou None, visão formatada)."""
    for pos, (caminho, grupo, formatada) in enumerate(lista):
        db.execute(
            "INSERT INTO tabs (id, window, position, active, path, encoding, eol, mixed_eol, preview, group_id)"
            " VALUES (?, 1, ?, ?, ?, 0, 0, 0, ?, ?)",
            (pos + 1, pos, int(pos == ativa), caminho, int(formatada), grupo),
        )


def grupo(id, nome, cor, recolhido=0, favorito=0, aberto=0):
    db.execute("INSERT INTO groups (id, window, name, color, collapsed, favorite, listed) VALUES (?, 1, ?, ?, ?, ?, ?)",
               (id, nome, cor, recolhido, favorito, aberto))


# Sem consulta de versão nova durante as capturas.
configurar(update_check=0)

if cena == "grupos":
    notas = escrever("notas.md", "# Notas\r\n")
    ideias = escrever("ideias.txt", "Ideias soltas\r\n")
    reuniao = escrever("Trabalho/reunião.md", """# Reunião de planejamento

**Data:** 10/12 · **Participantes:** Ana, Bruno, Carla

## Pauta

1. Revisar as entregas do mês
2. Definir as prioridades de janeiro
3. Dividir as tarefas

## Decisões

- [x] Lançar a versão nova na sexta
- [x] Ana cuida da página de download
- [ ] Bruno revisa o orçamento até quarta
- [ ] Marcar a próxima reunião

> Próximos passos no arquivo `roteiro.md`.
""")
    orcamento = escrever("Trabalho/orçamento.txt", "Orçamento\r\n")
    roteiro = escrever("Trabalho/roteiro.md", "# Roteiro\r\n")
    compras = escrever("Casa/compras.txt", "Café\r\n")
    receitas = escrever("Casa/receitas.md", "# Receitas\r\n")
    rust = escrever("Estudos/rust.md", "# Rust\r\n")
    ingles = escrever("Estudos/inglês.txt", "English\r\n")
    grupo(1, "Trabalho", 1, favorito=1, aberto=1)
    grupo(2, "Casa", 4)
    grupo(3, "Estudos", 6, recolhido=1)
    abas([(notas, None, 0), (reuniao, 1, 0), (orcamento, 1, 0), (roteiro, 1, 0), (compras, 2, 0),
          (receitas, 2, 0), (rust, 3, 0), (ingles, 3, 0), (ideias, None, 0)], ativa=1)
    configurar(favorites=notas + "\n" + ideias, folders=raiz, folder_open=raiz, sidebar=1, sidebar_width=250)

elif cena == "markdown":
    guia = escrever("guia.md", """# Guia rápido do projeto

Um resumo para quem chega, com **o essencial** e links para o resto.

## Como começar

1. Instale as dependências
2. Rode os testes com `cargo test`
3. Abra um *pull request* pequeno

## Comandos

| Comando | O que faz |
|---|---|
| `cargo build` | Compila |
| `cargo test` | Roda os testes |
| `cargo clippy` | Aponta problemas |

> Dúvidas? Abra uma issue antes de começar.

```rust
fn main() {
    println!("Olá!");
}
```

- [x] Ler este guia
- [ ] Fazer a primeira contribuição

Mais detalhes na [documentação](https://github.com/luizcomparin/better-notepad).
""")
    leia = escrever("leia-me.txt", "Leia-me\r\n")
    abas([(leia, None, 0), (guia, None, 1)], ativa=1)
    configurar(sidebar=0)

elif cena in ("imagens", "visualizador"):
    diario = escrever("viagem.md", """# Viagem para a serra

Fotos e anotações do fim de semana. Cada imagem é um selo: um clique abre a foto.

## Sábado

Chegamos cedo e subimos a trilha do mirante.

![Vista do mirante](imagens/mirante.png)

O caminho tem uns 4 km, com duas paradas para água.

## Domingo

![Gastos da viagem](imagens/gastos.png)

- [x] Hospedagem
- [x] Combustível
- [ ] Dividir as despesas
""")
    abas([(diario, None, 0)], ativa=0)
    configurar(sidebar=0)

elif cena == "cursores":
    contatos = escrever("contatos.json", """[
  { "nome": "Ana Souza", "cidade": "Curitiba", "ativo": true },
  { "nome": "Bruno Lima", "cidade": "Recife", "ativo": false },
  { "nome": "Carla Dias", "cidade": "Belém", "ativo": true },
  { "nome": "Diego Rocha", "cidade": "Natal", "ativo": true },
  { "nome": "Elisa Prado", "cidade": "Goiânia", "ativo": false }
]
""")
    abas([(contatos, None, 0)], ativa=0)
    configurar(sidebar=0, theme=1)

db.commit()
