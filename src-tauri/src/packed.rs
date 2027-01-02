//! Executáveis embutidos no app comprimidos com brotli (ver `build.rs`), que ele já leva por causa
//! dos arquivos da interface.

use std::io;

/// O arquivo como era antes de o `build.rs` comprimir.
pub fn unpack(packed: &[u8]) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    brotli::BrotliDecompress(&mut &packed[..], &mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_or_foreign_file_is_an_error() {
        let original = b"conteudo que vai comprimido ".repeat(64);
        let mut packed = Vec::new();
        brotli::BrotliCompress(&mut &original[..], &mut packed, &Default::default()).unwrap();
        assert_eq!(unpack(&packed).unwrap(), original, "inteiro, volta igual");
        assert!(unpack(&packed[..packed.len() - 4]).is_err(), "sem os últimos bytes");
        assert!(unpack(b"isto nao e brotli").is_err());
        assert!(unpack(&[]).is_err());
    }
}
