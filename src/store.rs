//! Banco local (SQLite): configurações, abas abertas, grupos de abas e textos ainda não salvos.
//!
//! Cada janela aberta é um processo e tem uma linha em `windows`. As abas de janelas
//! que já não existem são herdadas pela próxima que abrir.

use crate::document::{Encoding, Eol, Format, Stamp};
use rusqlite::{params, Connection, OptionalExtension, Result, TransactionBehavior};
use std::path::Path;
use std::time::Duration;

pub struct Store {
    connection: Connection,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedTab {
    pub id: i64,
    pub path: Option<String>,
    pub format: Format,
    pub stamp: Option<Stamp>,
    /// Texto com alterações não salvas. `None`: basta ler o arquivo.
    pub content: Option<String>,
    pub caret: i32,
    pub active: bool,
    /// Arquivo Markdown mostrado formatado.
    pub preview: bool,
    /// Aba sem arquivo criada como Markdown.
    pub markdown: bool,
    /// Grupo a que a aba pertence.
    pub group: Option<i64>,
}

/// Grupo de abas: nome, cor (índice na paleta) e se está recolhido.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedGroup {
    pub id: i64,
    pub name: String,
    pub color: usize,
    pub collapsed: bool,
    /// Está nos favoritos da barra lateral.
    pub favorite: bool,
    /// Aberto na barra lateral, mostrando as abas.
    pub listed: bool,
    /// Ordem das abas na barra lateral (ids), independente da barra de abas.
    pub order: Vec<i64>,
    /// Posição do grupo entre os grupos favoritos da barra lateral (menor vem antes).
    pub rank: i64,
}

/// Lugar de cada aba na janela.
#[derive(Clone, Copy)]
pub struct Place {
    pub id: i64,
    pub caret: i32,
    pub preview: bool,
    pub group: Option<i64>,
}

/// As abas na ordem em que aparecem, e os grupos que existem.
pub struct Arrangement {
    pub tabs: Vec<Place>,
    pub groups: Vec<SavedGroup>,
    pub active: i64,
}

impl SavedTab {
    /// A aba como texto, para mandá-la a outra janela (`from_message`). Vão o arquivo, o formato,
    /// o rascunho e a posição do cursor; o número e o grupo são da janela que recebe.
    pub fn to_message(&self) -> String {
        let index = |found: Option<usize>| found.map_or(0, |i| i as i64);
        let stamp = self.stamp.map_or_else(String::new, |s| format!("{} {}", s.modified_at, s.size));
        format!(
            "{}\n{}\n{}\n{}\n{stamp}\n{}\n{}\n{}\n{}\n{}",
            self.path.as_deref().unwrap_or_default(),
            index(Encoding::ALL.iter().position(|&e| e == self.format.encoding)),
            index(Eol::ALL.iter().position(|&e| e == self.format.eol)),
            self.format.mixed_eol as u8,
            self.caret,
            self.preview as u8,
            self.markdown as u8,
            self.content.is_some() as u8,
            self.content.as_deref().unwrap_or_default(),
        )
    }

    pub fn from_message(text: &str) -> Option<SavedTab> {
        let mut fields = text.splitn(10, '\n');
        let mut next = || fields.next();
        let path = next()?;
        let encoding = *Encoding::ALL.get(next()?.parse::<usize>().ok()?)?;
        let eol = *Eol::ALL.get(next()?.parse::<usize>().ok()?)?;
        let mixed_eol = next()? == "1";
        let stamp = next()?;
        let stamp = match stamp.split_once(' ') {
            Some((modified_at, size)) => Some(Stamp { modified_at: modified_at.parse().ok()?, size: size.parse().ok()? }),
            None => None,
        };
        let caret = next()?.parse().ok()?;
        let preview = next()? == "1";
        let markdown = next()? == "1";
        let drafted = next()? == "1";
        let content = next()?;
        Some(SavedTab {
            id: 0,
            path: (!path.is_empty()).then(|| path.to_owned()),
            format: Format { encoding, eol, mixed_eol },
            stamp,
            content: drafted.then(|| content.to_owned()),
            caret,
            active: false,
            preview,
            markdown,
            group: None,
        })
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        Store::prepare(Connection::open(path)?)
    }

    fn prepare(connection: Connection) -> Result<Store> {
        connection.busy_timeout(Duration::from_secs(3))?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS windows (id INTEGER PRIMARY KEY AUTOINCREMENT);
             CREATE TABLE IF NOT EXISTS tabs (
                 id INTEGER PRIMARY KEY,
                 window INTEGER NOT NULL,
                 position INTEGER NOT NULL DEFAULT 0,
                 active INTEGER NOT NULL DEFAULT 0,
                 caret INTEGER NOT NULL DEFAULT 0,
                 path TEXT,
                 encoding INTEGER NOT NULL,
                 eol INTEGER NOT NULL,
                 mixed_eol INTEGER NOT NULL,
                 modified_at INTEGER,
                 size INTEGER,
                 content TEXT
             );
             CREATE TABLE IF NOT EXISTS groups (
                 id INTEGER PRIMARY KEY,
                 window INTEGER NOT NULL,
                 name TEXT NOT NULL,
                 color INTEGER NOT NULL,
                 collapsed INTEGER NOT NULL
             );",
        )?;
        // Colunas que vieram depois da primeira versão do banco.
        let columns: Vec<String> =
            connection.prepare("SELECT name FROM pragma_table_info('tabs')")?.query_map([], |row| row.get(0))?.collect::<Result<_>>()?;
        for column in ["preview", "markdown"] {
            if !columns.iter().any(|c| c == column) {
                connection.execute(&format!("ALTER TABLE tabs ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"), [])?;
            }
        }
        if !columns.iter().any(|c| c == "group_id") {
            connection.execute("ALTER TABLE tabs ADD COLUMN group_id INTEGER", [])?;
        }
        let columns: Vec<String> =
            connection.prepare("SELECT name FROM pragma_table_info('groups')")?.query_map([], |row| row.get(0))?.collect::<Result<_>>()?;
        for column in ["favorite", "listed"] {
            if !columns.iter().any(|c| c == column) {
                connection.execute(&format!("ALTER TABLE groups ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"), [])?;
            }
        }
        if !columns.iter().any(|c| c == "sidebar_order") {
            connection.execute("ALTER TABLE groups ADD COLUMN sidebar_order TEXT NOT NULL DEFAULT ''", [])?;
        }
        if !columns.iter().any(|c| c == "sidebar_rank") {
            connection.execute("ALTER TABLE groups ADD COLUMN sidebar_rank INTEGER NOT NULL DEFAULT 0", [])?;
        }
        Ok(Store { connection })
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        let query = "SELECT value FROM settings WHERE key = ?1";
        self.connection.query_row(query, [key], |row| row.get(0)).optional().ok().flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.connection.execute("INSERT OR REPLACE INTO settings VALUES (?1, ?2)", [key, value])?;
        Ok(())
    }

    /// Registra uma janela e passa para ela as abas das que não estão mais vivas.
    /// `lock` marca a nova janela como viva antes que outro processo possa vê-la.
    pub fn start_window(&mut self, lock: impl FnOnce(i64), alive: impl Fn(i64) -> bool) -> Result<i64> {
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing = window_ids(&transaction)?;
        transaction.execute("INSERT INTO windows DEFAULT VALUES", [])?;
        let id = transaction.last_insert_rowid();
        lock(id);
        for dead in existing.into_iter().filter(|&other| !alive(other)) {
            transaction.execute("UPDATE tabs SET window = ?1 WHERE window = ?2", [id, dead])?;
            transaction.execute("UPDATE groups SET window = ?1 WHERE window = ?2", [id, dead])?;
            transaction.execute("DELETE FROM windows WHERE id = ?1", [dead])?;
        }
        transaction.commit()?;
        Ok(id)
    }

    pub fn others_alive(&self, window: i64, alive: impl Fn(i64) -> bool) -> Result<bool> {
        Ok(window_ids(&self.connection)?.into_iter().any(|id| id != window && alive(id)))
    }

    /// Esquece a janela e tudo que estava nela.
    pub fn forget_window(&mut self, window: i64) -> Result<()> {
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute("DELETE FROM tabs WHERE window = ?1", [window])?;
        transaction.execute("DELETE FROM groups WHERE window = ?1", [window])?;
        transaction.execute("DELETE FROM windows WHERE id = ?1", [window])?;
        transaction.commit()
    }

    pub fn tabs(&self, window: i64) -> Result<Vec<SavedTab>> {
        let mut statement = self.connection.prepare(
            "SELECT id, path, encoding, eol, mixed_eol, modified_at, size, content, caret, active, preview, markdown, group_id
             FROM tabs WHERE window = ?1 ORDER BY position, id",
        )?;
        let rows = statement.query_map([window], |row| {
            let modified_at: Option<i64> = row.get(5)?;
            let size: Option<i64> = row.get(6)?;
            Ok(SavedTab {
                id: row.get(0)?,
                path: row.get(1)?,
                format: Format {
                    encoding: Encoding::ALL.get(row.get::<_, u32>(2)? as usize).copied().unwrap_or(Encoding::Utf8),
                    eol: Eol::ALL.get(row.get::<_, u32>(3)? as usize).copied().unwrap_or(Eol::CrLf),
                    mixed_eol: row.get(4)?,
                },
                stamp: modified_at.zip(size).map(|(modified_at, size)| Stamp { modified_at, size }),
                content: row.get(7)?,
                caret: row.get(8)?,
                active: row.get(9)?,
                preview: row.get(10)?,
                markdown: row.get(11)?,
                group: row.get(12)?,
            })
        })?;
        rows.collect()
    }

    pub fn groups(&self, window: i64) -> Result<Vec<SavedGroup>> {
        let mut statement =
            self.connection.prepare("SELECT id, name, color, collapsed, favorite, listed, sidebar_order, sidebar_rank FROM groups WHERE window = ?1 ORDER BY id")?;
        let rows = statement.query_map([window], |row| {
            Ok(SavedGroup {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get::<_, u32>(2)? as usize,
                collapsed: row.get(3)?,
                favorite: row.get(4)?,
                listed: row.get(5)?,
                order: row.get::<_, String>(6)?.split(',').filter_map(|id| id.parse().ok()).collect(),
                rank: row.get(7)?,
            })
        })?;
        rows.collect()
    }

    /// Grava as abas alteradas e apaga as que saíram de `arrangement`.
    pub fn save(&mut self, window: i64, changed: &[SavedTab], arrangement: &Arrangement) -> Result<()> {
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for tab in changed {
            transaction.execute(
                "INSERT OR REPLACE INTO tabs
                 (id, window, path, encoding, eol, mixed_eol, modified_at, size, content, markdown)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    tab.id,
                    window,
                    tab.path,
                    Encoding::ALL.iter().position(|&e| e == tab.format.encoding).map(|i| i as i64),
                    Eol::ALL.iter().position(|&e| e == tab.format.eol).map(|i| i as i64),
                    tab.format.mixed_eol,
                    tab.stamp.map(|s| s.modified_at),
                    tab.stamp.map(|s| s.size),
                    tab.content,
                    tab.markdown,
                ],
            )?;
        }
        transaction.execute("UPDATE tabs SET position = -1 WHERE window = ?1", [window])?;
        for (position, tab) in arrangement.tabs.iter().enumerate() {
            transaction.execute(
                "UPDATE tabs SET position = ?1, caret = ?2, active = ?3, preview = ?4, group_id = ?5 WHERE id = ?6 AND window = ?7",
                params![position as i64, tab.caret, tab.id == arrangement.active, tab.preview, tab.group, tab.id, window],
            )?;
        }
        transaction.execute("DELETE FROM tabs WHERE window = ?1 AND position = -1", [window])?;
        transaction.execute("DELETE FROM groups WHERE window = ?1", [window])?;
        for group in &arrangement.groups {
            transaction.execute(
                "INSERT OR REPLACE INTO groups (id, window, name, color, collapsed, favorite, listed, sidebar_order, sidebar_rank)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    group.id,
                    window,
                    group.name,
                    group.color as i64,
                    group.collapsed,
                    group.favorite,
                    group.listed,
                    group.order.iter().map(i64::to_string).collect::<Vec<_>>().join(","),
                    group.rank,
                ],
            )?;
        }
        transaction.commit()
    }
}

fn window_ids(connection: &Connection) -> Result<Vec<i64>> {
    connection.prepare("SELECT id FROM windows")?.query_map([], |row| row.get(0))?.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::prepare(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn tab(id: i64, content: Option<&str>) -> SavedTab {
        SavedTab {
            id,
            path: Some("C:\\ação.txt".into()),
            format: Format { encoding: Encoding::Utf16Be, eol: Eol::Lf, mixed_eol: true },
            stamp: Some(Stamp { modified_at: 123, size: 4 }),
            content: content.map(Into::into),
            caret: 0,
            active: false,
            preview: false,
            markdown: id == 1,
            group: None,
        }
    }

    fn places(tabs: &[(i64, i32)]) -> Vec<Place> {
        tabs.iter().map(|&(id, caret)| Place { id, caret, preview: id == 2, group: None }).collect()
    }

    #[test]
    fn a_tab_survives_the_trip_to_another_window() {
        let draft = SavedTab { path: None, stamp: None, caret: 5, ..tab(4, Some("rascunho")) };
        for tab in [tab(1, Some("olá\n\nlinhas\r\n😀\n")), tab(2, None), tab(3, Some("")), draft] {
            let received = SavedTab::from_message(&tab.to_message()).unwrap();
            assert_eq!(received, SavedTab { id: 0, ..tab });
        }
        assert_eq!(SavedTab::from_message("lixo"), None);
    }

    #[test]
    fn tabs_round_trip_in_order_and_closed_ones_disappear() {
        let mut store = store();
        let window = store.start_window(|_| (), |_| true).unwrap();
        let (a, b) = (tab(1, Some("olá\n😀")), tab(2, None));
        store.save(window, &[a.clone(), b.clone()], &Arrangement { groups: Vec::new(), tabs: places(&[(2, 7), (1, 3)]), active: 1 }).unwrap();
        let expected = [SavedTab { caret: 7, preview: true, ..b.clone() }, SavedTab { caret: 3, active: true, ..a }];
        assert_eq!(store.tabs(window).unwrap(), expected);

        store.save(window, &[], &Arrangement { groups: Vec::new(), tabs: places(&[(2, 0)]), active: 2 }).unwrap();
        assert_eq!(store.tabs(window).unwrap(), [SavedTab { active: true, preview: true, ..b }]);
    }

    #[test]
    fn groups_round_trip_and_follow_their_tabs() {
        let mut store = store();
        let window = store.start_window(|_| (), |_| true).unwrap();
        let group = SavedGroup { id: 9, name: "Trabalho & casa".into(), color: 3, collapsed: true, favorite: true, listed: true, order: vec![2, 1], rank: 5 };
        let mut tabs = places(&[(1, 0), (2, 0)]);
        tabs[1].group = Some(9);
        let arrangement = Arrangement { tabs, groups: vec![group.clone()], active: 1 };
        store.save(window, &[tab(1, None), tab(2, None)], &arrangement).unwrap();
        assert_eq!(store.groups(window).unwrap(), std::slice::from_ref(&group));
        assert_eq!(store.tabs(window).unwrap().iter().map(|t| t.group).collect::<Vec<_>>(), [None, Some(9)]);

        // Uma janela morta deixa os grupos para a próxima.
        let heir = store.start_window(|_| (), |id| id != window).unwrap();
        assert_eq!(store.groups(heir).unwrap(), [group]);

        // O grupo que sai do arranjo sai do banco.
        store.save(heir, &[], &Arrangement { tabs: places(&[(1, 0)]), groups: Vec::new(), active: 1 }).unwrap();
        assert!(store.groups(heir).unwrap().is_empty());
        store.forget_window(heir).unwrap();
        assert!(store.groups(heir).unwrap().is_empty());
    }

    #[test]
    fn only_dead_windows_are_inherited() {
        let mut store = store();
        let dead = store.start_window(|_| (), |_| true).unwrap();
        store.save(dead, &[tab(1, Some("rascunho"))], &Arrangement { groups: Vec::new(), tabs: places(&[(1, 0)]), active: 1 }).unwrap();
        let live = store.start_window(|_| (), |_| true).unwrap();
        store.save(live, &[tab(2, None)], &Arrangement { groups: Vec::new(), tabs: places(&[(2, 0)]), active: 2 }).unwrap();
        assert!(store.others_alive(dead, |_| true).unwrap());

        let heir = store.start_window(|_| (), |id| id == live).unwrap();
        assert_eq!(store.tabs(heir).unwrap().len(), 1);
        assert_eq!(store.tabs(heir).unwrap()[0].content.as_deref(), Some("rascunho"));
        assert_eq!(store.tabs(live).unwrap().len(), 1);

        store.forget_window(live).unwrap();
        assert!(!store.others_alive(heir, |_| true).unwrap());
    }

    #[test]
    fn old_databases_gain_the_new_columns() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE tabs (id INTEGER PRIMARY KEY, window INTEGER NOT NULL, position INTEGER NOT NULL DEFAULT 0,
                 active INTEGER NOT NULL DEFAULT 0, caret INTEGER NOT NULL DEFAULT 0, path TEXT, encoding INTEGER NOT NULL,
                 eol INTEGER NOT NULL, mixed_eol INTEGER NOT NULL, modified_at INTEGER, size INTEGER, content TEXT);
                 INSERT INTO tabs (id, window, encoding, eol, mixed_eol, content) VALUES (1, 1, 0, 0, 0, 'velho');
                 CREATE TABLE groups (id INTEGER PRIMARY KEY, window INTEGER NOT NULL, name TEXT NOT NULL,
                 color INTEGER NOT NULL, collapsed INTEGER NOT NULL);
                 INSERT INTO groups VALUES (5, 1, 'velho', 0, 0);",
            )
            .unwrap();
        let store = Store::prepare(connection).unwrap();
        assert!(!store.tabs(1).unwrap()[0].preview);
        assert!(!store.tabs(1).unwrap()[0].markdown);
        assert_eq!(store.tabs(1).unwrap()[0].group, None);
        assert!(!store.groups(1).unwrap()[0].favorite);
        assert!(store.groups(1).unwrap()[0].order.is_empty());
        // Abrir de novo não tenta criar a coluna outra vez.
        Store::prepare(store.connection).unwrap();
    }

    #[test]
    fn settings_round_trip() {
        let store = store();
        assert_eq!(store.setting("zoom"), None);
        store.set_setting("zoom", "100").unwrap();
        store.set_setting("zoom", "120").unwrap();
        assert_eq!(store.setting("zoom").as_deref(), Some("120"));
    }
}
