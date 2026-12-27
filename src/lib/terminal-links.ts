/**
 * Se o clique num link do terminal deve abri-lo. O xterm avisa com qualquer botão do mouse e também
 * quando se arrasta sobre o link para copiar o endereço.
 */
export const opensLink = (e: Pick<MouseEvent, "button">, hasSelection: boolean) => e.button === 0 && !hasSelection;
