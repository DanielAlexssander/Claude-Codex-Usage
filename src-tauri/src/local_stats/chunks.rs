//! Leitura dos registros em pedaços: a memória de pico não cresce com o arquivo. Só linhas completas
//! são entregues; a cortada no fim fica para a varredura seguinte.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// Lê no máximo isto por arquivo e por varredura; o resto fica para as seguintes.
pub(crate) const MAX_PER_SCAN: u64 = 64 * 1024 * 1024;
/// Tamanho de cada pedaço lido do disco (uma linha maior que isto faz o buffer crescer).
const PIECE: usize = 1 << 20;

/// Lê o que há em `path` a partir de `start` (no máximo `limit` bytes) e entrega blocos de linhas
/// completas. Devolve os bytes entregues, também quando a leitura falha no meio.
pub(crate) fn read_lines(path: &Path, start: u64, limit: u64, on_block: impl FnMut(&[u8])) -> (u64, io::Result<()>) {
    let file = std::fs::File::open(path).and_then(|mut f| f.seek(SeekFrom::Start(start)).map(|_| f));
    match file {
        Ok(file) => complete_lines(file, limit, PIECE, on_block),
        Err(e) => (0, Err(e)),
    }
}

fn complete_lines(reader: impl Read, limit: u64, piece: usize, mut on_block: impl FnMut(&[u8])) -> (u64, io::Result<()>) {
    let mut source = reader.take(limit);
    let mut buf = Vec::new();
    let mut delivered = 0u64;
    loop {
        let kept = buf.len();
        match (&mut source).take(piece as u64).read_to_end(&mut buf) {
            Ok(0) => return (delivered, Ok(())),
            Ok(_) => {}
            Err(e) => return (delivered, Err(e)),
        }
        // o que sobrou da volta anterior não tem quebra de linha: só o pedaço novo é procurado
        if let Some(i) = buf[kept..].iter().rposition(|&b| b == b'\n') {
            let end = kept + i + 1;
            on_block(&buf[..end]);
            delivered += end as u64;
            buf.drain(..end);
        }
    }
}

/// As linhas em texto de um bloco; a que não é UTF-8 é pulada. Validar e cortar o bloco de uma vez
/// é bem mais rápido que fazer isso byte a byte, linha por linha.
pub(crate) fn text_lines(block: &[u8], mut on_line: impl FnMut(&str)) {
    match std::str::from_utf8(block) {
        Ok(text) => text.split('\n').for_each(on_line),
        Err(_) => {
            for raw in block.split(|&b| b == b'\n') {
                if let Ok(line) = std::str::from_utf8(raw) {
                    on_line(line);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O jeito antigo: tudo de uma vez num buffer, até a última quebra de linha.
    fn whole(data: &[u8], limit: u64) -> &[u8] {
        let buf = &data[..data.len().min(limit as usize)];
        match buf.iter().rposition(|&b| b == b'\n') {
            Some(i) => &buf[..i + 1],
            None => &[],
        }
    }

    fn cases() -> Vec<Vec<u8>> {
        let long = [vec![b'x'; 500], b"\n".to_vec()].concat();
        vec![
            Vec::new(),
            b"sem quebra".to_vec(),
            b"\n".to_vec(),
            b"\n\n\nfim".to_vec(),
            b"um\ndois\ntres\n".to_vec(),
            b"um\r\ndois\r\ncortada".to_vec(),
            b"ok\n\xff\xfe invalido\nacentua\xc3\xa7\xc3\xa3o\n\xc3".to_vec(),
            [&long[..], b"curta\n", &long[..], &long[..], b"resto"].concat(),
        ]
    }

    #[test]
    fn pieces_deliver_the_same_bytes_as_a_single_buffer() {
        for data in cases() {
            for piece in [1, 2, 3, 7, 64, 499, 501, 4096] {
                for limit in [0, 1, 4, 10, 501, u64::MAX] {
                    let mut got = Vec::new();
                    let (done, result) = complete_lines(&data[..], limit, piece, |block| {
                        assert_eq!(block.last(), Some(&b'\n'), "bloco sempre termina numa linha completa");
                        got.extend_from_slice(block);
                    });
                    assert!(result.is_ok());
                    assert_eq!(got, whole(&data, limit), "pedaço {piece}, limite {limit}");
                    assert_eq!(done, got.len() as u64);
                }
            }
        }
    }

    /// Falha depois de entregar os primeiros bytes.
    struct Failing<'a>(&'a [u8]);

    impl Read for Failing<'_> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return Err(io::Error::other("disco"));
            }
            self.0.read(out)
        }
    }

    #[test]
    fn a_read_error_keeps_what_was_already_delivered() {
        let mut got = Vec::new();
        let (done, result) = complete_lines(Failing(b"um\ndois\ncorta"), u64::MAX, 4, |b| got.extend_from_slice(b));
        assert!(result.is_err());
        assert_eq!(got, b"um\ndois\n");
        assert_eq!(done, 8);
    }

    #[test]
    fn text_lines_match_splitting_the_bytes_line_by_line() {
        let mut all = cases();
        all.push(b"um\n\xff\ndois\r\n\xc3\n\ntres".to_vec());
        for data in all {
            let want: Vec<&str> = data.split(|&b| b == b'\n').filter_map(|raw| std::str::from_utf8(raw).ok()).collect();
            let mut got = Vec::new();
            text_lines(&data, |line| got.push(line.to_string()));
            assert_eq!(got, want);
        }
    }

    #[test]
    fn a_missing_file_reads_nothing() {
        let (done, result) = read_lines(Path::new("nao-existe.jsonl"), 0, MAX_PER_SCAN, |_| panic!("nada a entregar"));
        assert_eq!(done, 0);
        assert!(result.is_err());
    }
}
