//! A leitura em pedaços tem de somar exatamente o mesmo que o arquivo lido de uma vez.

use super::*;

fn usage(id: &str, tokens: u64, extra: &str) -> Vec<u8> {
    let ts = (Utc::now() - CDuration::minutes(5)).to_rfc3339();
    format!(
        r#"{{"type":"assistant","timestamp":"{ts}","sessionId":"s1","requestId":"r{id}","message":{{"id":"m{id}","model":"claude-sonnet-4-5","content":"{extra}","usage":{{"input_tokens":{tokens}}}}}}}"#
    )
    .into_bytes()
}

fn cwd(path: &str) -> Vec<u8> {
    format!(r#"{{"type":"user","cwd":"{path}","message":{{"role":"user"}}}}"#).into_bytes()
}

/// Linhas com os casos difíceis; a última fica cortada (sem a quebra de linha).
fn content() -> Vec<u8> {
    let mut invalid = usage("3", 400, "x");
    let at = invalid.len() / 2;
    invalid.insert(at, 0xff);
    let mut crlf = usage("2", 20, "");
    crlf.push(b'\r');
    let lines = [
        usage("1", 1, ""),                              // antes de qualquer `cwd`
        cwd("/work/demo"),
        crlf,
        invalid,                                        // pulada
        b"{\"type\":\"assistant\",\"usage\" quebrado".to_vec(), // JSON inválido
        Vec::new(),
        usage("4", 300, &"y".repeat(3 << 20)),          // maior que um pedaço
        usage("4", 300, ""),                            // repetida: conta uma vez
        usage("5", 4000, &"á".repeat(700_000)),         // acento atravessando o corte
    ];
    let mut data = lines.join(&b'\n');
    data.push(b'\n');
    data.extend(usage("6", 50_000, ""));
    data
}

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("claude-usage-read-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("projects").join("C--x-proj")).unwrap();
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("projects").join("C--x-proj").join("sess.jsonl")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// (entrada, projeto) de cada registro, em ordem.
fn rows(s: &Scanner) -> Vec<(u64, String)> {
    let mut rows: Vec<_> = s.records.values().map(|r| (r.input, s.projects.name(r.project).to_string())).collect();
    rows.sort();
    rows
}

#[test]
fn whole_buffer_reads_the_hard_cases() {
    let temp = Temp::new("inteiro");
    let mut s = Scanner::new();
    let data = content();
    let (consumed, project) = s.ingest(&temp.file(), &data, None);
    assert_eq!(consumed, data.iter().rposition(|&b| b == b'\n').unwrap() + 1);
    assert_eq!(project.map(|p| s.projects.name(p)), Some("/work/demo"));
    let demo = || "/work/demo".to_string();
    assert_eq!(rows(&s), [(1, format!("{NO_PATH}proj")), (20, demo()), (300, demo()), (4000, demo())]);
}

/// O jeito antigo: um buffer só, do offset até o fim.
#[derive(Default)]
struct Old {
    scanner: Scanner,
    offset: usize,
    project: Option<u32>,
}

impl Old {
    fn read(&mut self, path: &Path) {
        let data = std::fs::read(path).unwrap();
        if data.len() < self.offset {
            self.offset = 0;
        }
        let (consumed, project) = self.scanner.ingest(path, &data[self.offset..], self.project);
        self.offset += consumed;
        self.project = self.project.or(project);
    }
}

#[test]
fn appended_truncated_and_replaced_files_match_the_single_buffer_read() {
    let temp = Temp::new("passos");
    let path = temp.file();
    let (mut new, mut old) = (Scanner::new(), Old::default());
    let mut step = |data: &[u8], inputs: &[u64]| {
        std::fs::write(&path, data).unwrap();
        new.read_file(&path, &std::fs::metadata(&path).unwrap(), SystemTime::UNIX_EPOCH);
        old.read(&path);
        assert_eq!(new.files[&path].offset, old.offset as u64);
        assert_eq!(rows(&new), rows(&old.scanner));
        assert_eq!(rows(&new).iter().map(|r| r.0).collect::<Vec<_>>(), inputs);
    };
    let first = content();
    step(&first, &[1, 20, 300, 4000]);
    // a linha cortada se completa
    let completed = [&first[..], b"\n"].concat();
    step(&completed, &[1, 20, 300, 4000, 50_000]);
    // truncado: lê desde o começo
    let short = [usage("7", 7, ""), b"\n".to_vec()].concat();
    step(&short, &[1, 7, 20, 300, 4000, 50_000]);
    // substituído por um maior: segue de onde estava, como antes
    let bigger = [usage("8", 8, &"z".repeat(short.len())), b"\n".to_vec(), usage("9", 9, ""), b"\n".to_vec()].concat();
    step(&bigger, &[1, 7, 9, 20, 300, 4000, 50_000]);
}
