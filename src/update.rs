//! Aviso de versão nova: ler a resposta do GitHub e comparar versões. Portátil; a consulta e o
//! aviso ficam em `win::update`.

/// Versão deste `.exe`, a do `Cargo.toml`.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// `tag_name` da resposta de `releases/latest` da API do GitHub, sem o `v` do começo. Procura só
/// esse campo, para não precisar de um leitor de JSON inteiro.
pub fn latest_tag(json: &str) -> Option<String> {
    let rest = &json[json.find("\"tag_name\"")? + "\"tag_name\"".len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let tag = &rest[..rest.find('"')?];
    let tag = tag.strip_prefix('v').unwrap_or(tag);
    (!tag.is_empty()).then(|| tag.to_owned())
}

/// Números de `1.2.3`. Um sufixo como `-beta` faz a versão não ser reconhecida: versões de teste
/// não são anunciadas.
fn numbers(version: &str) -> Option<Vec<u64>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

/// `true` se `latest` é mais nova que `current`. Versões que não dá para ler nunca são.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (numbers(latest), numbers(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_tag() {
        let json = r#"{"url":"x","tag_name": "v1.2.0","name":"Better Notepad v1.2.0"}"#;
        assert_eq!(latest_tag(json).as_deref(), Some("1.2.0"));
        assert_eq!(latest_tag(r#"{"tag_name":"2.0.1"}"#).as_deref(), Some("2.0.1"));
        assert_eq!(latest_tag(r#"{"message":"Not Found"}"#), None);
        assert_eq!(latest_tag(r#"{"tag_name":""}"#), None);
        assert_eq!(latest_tag(r#"{"tag_name": 3}"#), None);
        assert_eq!(latest_tag(r#"{"tag_name":"v1.0"#), None);
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("1.0.1", "1.0.0"));
        assert!(is_newer("1.10.0", "1.9.9"));
        assert!(is_newer("2.0.0", "1.99.99"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("0.9.0", "1.0.0"));
        assert!(!is_newer("1.1.0-beta", "1.0.0"));
        assert!(!is_newer("", "1.0.0"));
        assert!(numbers(CURRENT).is_some(), "a versão do Cargo.toml precisa ser lida");
    }
}
