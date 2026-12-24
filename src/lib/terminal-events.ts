// Mensagens do processo que mantém um terminal (ver `terminal-host/src/protocol.rs`):
// [tipo u8][tamanho u32 LE][dados].

export type TerminalEvent =
  | { kind: "output"; bytes: Uint8Array }
  /** a tela inteira com o histórico, para desenhar do zero */
  | { kind: "snapshot"; cols: number; rows: number; bytes: Uint8Array }
  /** em uso em outra janela */
  | { kind: "parked" }
  | { kind: "exit" };

const HEADER = 5;

/** `null`: mensagem desconhecida ou pela metade. */
export function decodeEvent(frame: Uint8Array): TerminalEvent | null {
  if (frame.length < HEADER) return null;
  const view = new DataView(frame.buffer, frame.byteOffset, frame.byteLength);
  const data = frame.subarray(HEADER);
  if (view.getUint32(1, true) !== data.length) return null;
  switch (frame[0]) {
    case 1:
      return { kind: "output", bytes: data };
    case 2:
      if (data.length < 4) return null;
      return { kind: "snapshot", cols: view.getUint16(HEADER, true), rows: view.getUint16(HEADER + 2, true), bytes: data.subarray(4) };
    case 3:
      return { kind: "parked" };
    case 4:
      return { kind: "exit" };
    default:
      return null;
  }
}

/** O inverso, para a prévia no navegador e os testes. */
export function encodeEvent(kind: 1 | 2 | 3 | 4, data: Uint8Array = new Uint8Array()): Uint8Array {
  const frame = new Uint8Array(HEADER + data.length);
  frame[0] = kind;
  new DataView(frame.buffer).setUint32(1, data.length, true);
  frame.set(data, HEADER);
  return frame;
}
