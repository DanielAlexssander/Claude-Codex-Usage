//! A última versão publicada no GitHub: consulta, leitura e comparação com a que está rodando.
//!
//! É a API pública do repositório: nenhuma credencial nem dado do usuário é enviado.

use semver::Version;
use serde_json::Value;
use std::time::Duration;

const REPO_URL: &str = "https://github.com/DanielAlexssander/Claude-Codex-Usage";
const LATEST_URL: &str = "https://api.github.com/repos/DanielAlexssander/Claude-Codex-Usage/releases/latest";
/// O GitHub recusa pedidos sem identificação; esta não diz nada sobre quem usa.
const USER_AGENT: &str = "claude-codex-usage-app";
/// O arquivo desta plataforma na página da versão (ver `.github/workflows/build.yml`).
const ASSET: &str = if cfg!(windows) { "Claude-Codex-Usage.exe" } else { "Claude-Codex-Usage_macOS_universal.dmg" };

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub url: String,
    pub size: u64,
    /// SHA-256 calculado pelo GitHub, em hexadecimal; sem ele o app não instala o arquivo
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    /// `None` enquanto o arquivo desta plataforma ainda não foi anexado
    pub asset: Option<Asset>,
}

impl Release {
    /// Vale a pena avisar? Só com o arquivo já publicado: a página existe antes dele.
    pub fn is_update_for(&self, current: &Version) -> bool {
        self.version > *current && self.asset.is_some()
    }
}

pub fn page_url(version: &Version) -> String {
    format!("{REPO_URL}/releases/tag/v{version}")
}

pub fn current() -> Version {
    // o Cargo só compila com uma versão válida; o zero nunca é usado
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0))
}

/// Só HTTPS, também nos redirecionamentos.
pub fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .https_only(true)
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())
}

pub async fn latest(client: &reqwest::Client) -> Result<Release, String> {
    let resp = client
        .get(LATEST_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    parse(&resp.json().await.map_err(|e| e.to_string())?)
}

fn parse(v: &Value) -> Result<Release, String> {
    let tag = v["tag_name"].as_str().ok_or("resposta sem o nome da versão")?;
    let version = tag
        .strip_prefix('v')
        .and_then(|t| Version::parse(t).ok())
        .ok_or_else(|| format!("nome de versão inesperado: {tag}"))?;
    let asset = v["assets"].as_array().and_then(|list| list.iter().find_map(|a| parse_asset(a, &version)));
    Ok(Release { version, asset })
}

/// O arquivo desta plataforma, se o envio terminou e o endereço é o desta versão neste repositório.
fn parse_asset(a: &Value, version: &Version) -> Option<Asset> {
    let url = a["browser_download_url"].as_str()?;
    let uploaded = a["name"] == ASSET && a["state"] == "uploaded";
    if !uploaded || url != format!("{REPO_URL}/releases/download/v{version}/{ASSET}") {
        return None;
    }
    let sha256 = a["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase);
    Some(Asset { url: url.into(), size: a["size"].as_u64()?, sha256 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer(tag: &str) -> Value {
        json!({
            "tag_name": tag,
            "assets": [
                { "name": "outro.txt", "state": "uploaded", "size": 1, "browser_download_url": "https://example.com/outro.txt" },
                {
                    "name": ASSET, "state": "uploaded", "size": 42,
                    "digest": format!("sha256:{}", "AB".repeat(32)),
                    "browser_download_url": format!("{REPO_URL}/releases/download/{tag}/{ASSET}"),
                },
            ],
        })
    }

    fn with_asset(key: &str, value: Value) -> Release {
        let mut v = answer("v9.0.0");
        v["assets"][1][key] = value;
        parse(&v).unwrap()
    }

    #[test]
    fn reads_the_version_and_the_file_of_this_platform() {
        let release = parse(&answer("v1.8.0")).unwrap();
        assert_eq!(release.version, Version::new(1, 8, 0));
        let asset = release.asset.unwrap();
        assert_eq!((asset.size, asset.sha256), (42, Some("ab".repeat(32))));
        assert_eq!(page_url(&release.version), format!("{REPO_URL}/releases/tag/v1.8.0"));
    }

    #[test]
    fn compares_versions_by_number_and_not_by_text() {
        let newer = |tag: &str, current: &str| {
            parse(&answer(tag)).unwrap().is_update_for(&Version::parse(current).unwrap())
        };
        assert!(newer("v1.10.0", "1.9.9"));
        assert!(newer("v2.0.0", "1.10.0"));
        assert!(!newer("v1.8.0", "1.8.0"));
        assert!(!newer("v1.7.3", "1.8.0"));
        // a versão final sai depois dos testes dela
        assert!(newer("v1.8.0", "1.8.0-beta.1"));
    }

    #[test]
    fn a_release_without_its_file_is_not_an_update_yet() {
        let current = Version::new(1, 0, 0);
        assert!(with_asset("size", json!(42)).is_update_for(&current));
        assert!(!with_asset("state", json!("starter")).is_update_for(&current));
        assert!(!with_asset("name", json!("outro-nome.exe")).is_update_for(&current));
        assert!(!parse(&json!({ "tag_name": "v9.0.0" })).unwrap().is_update_for(&current));
    }

    #[test]
    fn a_file_from_another_place_is_refused() {
        for url in [
            format!("https://example.com/{ASSET}"),
            format!("{REPO_URL}.evil.com/releases/download/v9.0.0/{ASSET}"),
            format!("https://github.com/outra-pessoa/Claude-Codex-Usage/releases/download/v9.0.0/{ASSET}"),
            // o arquivo de outra versão deste repositório
            format!("{REPO_URL}/releases/download/v1.0.0/{ASSET}"),
        ] {
            assert_eq!(with_asset("browser_download_url", json!(url)).asset, None, "{url}");
        }
    }

    #[test]
    fn a_missing_or_strange_digest_is_not_trusted() {
        for digest in [json!(null), json!("md5:abc"), json!("sha256:abc"), json!(format!("sha256:{}", "zz".repeat(32)))] {
            assert_eq!(with_asset("digest", digest).asset.unwrap().sha256, None);
        }
    }

    #[test]
    fn strange_answers_are_errors() {
        for v in [json!({}), json!([]), answer("1.8.0"), answer("v1.8"), answer("latest"), answer("v1.8.0/../x")] {
            assert!(parse(&v).is_err(), "{v}");
        }
    }

    #[test]
    fn this_build_knows_its_version() {
        assert!(current() > Version::new(1, 7, 3));
    }
}
