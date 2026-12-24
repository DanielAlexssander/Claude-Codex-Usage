//! Terminais do Claude e do Codex que podem ser vistos e usados em mais de um lugar (como no tmux).
//!
//! Os comandos `claude` e `codex` do PATH passam a ser uma cópia deste programa (`shim`). Ela abre um
//! processo em segundo plano (`host`), que roda a CLI de verdade num pseudoterminal e atende a janela
//! em que o comando foi digitado e a do app pelo mesmo pipe (`pipe`, `protocol`).
//!
//! O que passa pelos terminais nunca vai para log nem para disco.

pub mod locate;
pub mod protocol;

#[cfg(windows)]
pub mod launch;
#[cfg(windows)]
pub mod pipe;

#[cfg(feature = "host")]
pub mod filter;
#[cfg(feature = "host")]
pub mod screen;

#[cfg(all(windows, feature = "host"))]
pub mod console;
#[cfg(all(windows, feature = "host"))]
pub mod host;
#[cfg(all(windows, feature = "host"))]
pub mod shim;
