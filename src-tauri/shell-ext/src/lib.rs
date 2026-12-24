//! DLL do menu "Abrir com IA" no primeiro nível do botão direito do Windows 11.
//!
//! O pacote MSIX (`AppxManifest.xml`) registra esta DLL como servidor COM de um
//! `IExplorerCommand`; o Explorer a carrega num processo substituto (`dllhost.exe`). Aqui ficam a
//! fábrica e as funções exportadas; os comandos estão em `command`.

#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod command;
mod launch;
#[cfg(windows)]
mod log;
#[cfg(windows)]
mod server;
