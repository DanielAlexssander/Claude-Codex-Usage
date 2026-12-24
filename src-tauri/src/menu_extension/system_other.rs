//! Fora do Windows não há pacote nem certificado.

pub fn windows_build() -> u32 {
    0
}
pub fn family_name(_name: &str, _publisher: &str) -> Option<String> {
    None
}
pub fn family_installed(_family: &str) -> bool {
    false
}
pub fn certificate_in_store(_der: &[u8], _store: &str) -> bool {
    false
}
