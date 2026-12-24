//! Consultas ao Windows usadas pela extensão do menu. Nada aqui grava.

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows_sys::Win32::Security::Cryptography::{
    CertCloseStore, CertCreateCertificateContext, CertFindCertificateInStore, CertFreeCertificateContext,
    CertOpenStore, CERT_CONTEXT, CERT_FIND_EXISTING, CERT_STORE_OPEN_EXISTING_FLAG, CERT_STORE_PROV_SYSTEM_W,
    CERT_STORE_READONLY_FLAG, CERT_SYSTEM_STORE_CURRENT_USER, CERT_SYSTEM_STORE_LOCAL_MACHINE, X509_ASN_ENCODING,
};
use windows_sys::Win32::Storage::Packaging::Appx::{GetPackagesByPackageFamily, PackageFamilyNameFromId, PACKAGE_ID};
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Número de compilação real (0 se não der para ler).
pub fn windows_build() -> u32 {
    // SAFETY: estrutura só de números; o tamanho vai no primeiro campo, como a função exige
    unsafe {
        let mut info: OSVERSIONINFOW = std::mem::zeroed();
        info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
        if RtlGetVersion(&mut info) == 0 { info.dwBuildNumber } else { 0 }
    }
}

/// `Nome_hashDoPublisher`, calculado pelo próprio Windows.
pub fn family_name(name: &str, publisher: &str) -> Option<String> {
    let (mut name, mut publisher) = (wide(name), wide(publisher));
    // SAFETY: estrutura zerada é válida (ponteiros nulos e números zero)
    let mut id: PACKAGE_ID = unsafe { std::mem::zeroed() };
    id.name = name.as_mut_ptr();
    id.publisher = publisher.as_mut_ptr();
    let mut length = 0u32;
    // SAFETY: `id` aponta para textos terminados em zero que vivem até o fim; sem buffer, a
    // função só informa o tamanho
    if unsafe { PackageFamilyNameFromId(&id, &mut length, std::ptr::null_mut()) } != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    let mut buffer = vec![0u16; length as usize];
    // SAFETY: o buffer tem `length` posições
    if unsafe { PackageFamilyNameFromId(&id, &mut length, buffer.as_mut_ptr()) } != ERROR_SUCCESS {
        return None;
    }
    buffer.get(..(length as usize).checked_sub(1)?).map(String::from_utf16_lossy)
}

pub fn family_installed(family: &str) -> bool {
    let family = wide(family);
    let (mut count, mut length) = (0u32, 0u32);
    // SAFETY: sem os buffers de saída, a função só conta os pacotes da família
    unsafe {
        GetPackagesByPackageFamily(family.as_ptr(), &mut count, std::ptr::null_mut(), &mut length, std::ptr::null_mut());
    }
    count > 0
}

/// Se o certificado (DER) está no repositório `store` do usuário ou do computador. Só lê.
pub fn certificate_in_store(der: &[u8], store: &str) -> bool {
    let Ok(length) = u32::try_from(der.len()) else { return false };
    // SAFETY: o ponteiro e o tamanho são os do próprio buffer; a função copia os bytes
    let certificate = unsafe { CertCreateCertificateContext(X509_ASN_ENCODING, der.as_ptr(), length) };
    if certificate.is_null() {
        return false;
    }
    let name = wide(store);
    let found = [CERT_SYSTEM_STORE_CURRENT_USER, CERT_SYSTEM_STORE_LOCAL_MACHINE]
        .into_iter()
        .any(|location| store_has(location, &name, certificate));
    // SAFETY: contexto criado acima e liberado uma vez
    unsafe { CertFreeCertificateContext(certificate) };
    found
}

/// `name` é UTF-16 terminado em zero; `certificate` é um contexto válido.
fn store_has(location: u32, name: &[u16], certificate: *const CERT_CONTEXT) -> bool {
    let flags = location | CERT_STORE_READONLY_FLAG | CERT_STORE_OPEN_EXISTING_FLAG;
    // SAFETY: `name` vive durante a chamada; o repositório é aberto só para leitura
    let store = unsafe { CertOpenStore(CERT_STORE_PROV_SYSTEM_W, 0, 0, flags, name.as_ptr().cast()) };
    if store.is_null() {
        return false;
    }
    // SAFETY: repositório e contexto válidos; o contexto achado é liberado antes de fechar
    unsafe {
        let found = CertFindCertificateInStore(
            store,
            X509_ASN_ENCODING,
            0,
            CERT_FIND_EXISTING,
            certificate.cast(),
            std::ptr::null(),
        );
        let exists = !found.is_null();
        if exists {
            CertFreeCertificateContext(found);
        }
        CertCloseStore(store, 0);
        exists
    }
}
