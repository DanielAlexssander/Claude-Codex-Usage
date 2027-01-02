//! Empates nas listas de modelos e projetos têm ordem fixa: sem isso o `HashMap` os trocaria de lugar a
//! cada atualização e o `diagnostico.json` seria regravado sem novidade.

use super::*;

/// Uma resposta com os mesmos tokens das demais, num modelo sem preço (custo 0 para todos).
fn tied(model: &str, cwd: &str) -> String {
    let ts = (Utc::now() - CDuration::minutes(5)).to_rfc3339();
    format!(
        r#"{{"type":"assistant","timestamp":"{ts}","sessionId":"s1","requestId":"{model}{cwd}","cwd":"{cwd}","message":{{"id":"m","model":"{model}","usage":{{"input_tokens":10}}}}}}"#
    ) + "\n"
}

#[test]
fn ties_in_models_and_projects_are_ordered_by_name() {
    let mut scanner = Scanner::new();
    let folders = ["/p/h", "/p/c", "/p/f", "/q/a", "/p/a", "/p/e", "/b/a", "/p/b", "/p/g", "/p/d"];
    let models = ["h", "c", "f", "a", "a", "e", "a", "b", "g", "d"];
    for (folder, model) in folders.iter().zip(models) {
        let line = tied(&format!("modelo-{model}"), folder);
        scanner.ingest(Path::new("x.jsonl"), line.as_bytes(), None);
    }
    let stats = scanner.compute(None);
    let names: Vec<&str> = stats.models.iter().map(|m| m.model.as_str()).collect();
    let want: Vec<String> = "abcdefgh".chars().map(|c| format!("modelo-{c}")).collect();
    assert_eq!(names, want);
    // três pastas "a": o caminho desempata
    let paths: Vec<&str> = stats.projects.iter().filter_map(|p| p.path.as_deref()).collect();
    assert_eq!(paths, ["/b/a", "/p/a", "/q/a", "/p/b", "/p/c", "/p/d", "/p/e", "/p/f", "/p/g", "/p/h"]);
}
