# Mascotes do Codex por estado

Desenho próprio em pixel-art, feito a partir de uma imagem do mascote do Codex, com histórias inspiradas nas
animações do Claude em `../mascot` (coleção "extended" de <https://github.com/Harriszed/mascot-studio>).

- `idle.svg` é a pose de base. Os outros arquivos têm **os mesmos nomes** dos mascotes do Claude.
- `task-done.svg`: terminou e o usuário ainda não abriu o terminal. Usa enquadramento mais fechado (190x200), para a
  caixa de 50x52 do card, como o do Claude.
- `out-of-usage.svg`: o uso da conta acabou. Só a bateria no canto muda de cor, para ser reconhecida em tamanho pequeno.
- Os demais têm a mesma proporção dos do Claude (240x220). A grade é de 48x44: no tamanho usado pelo app, cada bloco é 1 pixel.
- Fundo transparente, repetição contínua e quadro parado com `prefers-reduced-motion`.

O personagem pertence à OpenAI. Antes de distribuir o app com estes arquivos, confirme se pode usá-los.

Os cartões não tocam estes arquivos direto: as dezenas de animações de cada um ocupariam a página o tempo todo.
Eles usam as tiras de `tiras/` (um quadro ao lado do outro) e os tempos de `src/lib/mascot-frames.ts`, os dois
gerados a partir daqui (mudou um SVG? rode `node scripts/mascot-strips.cjs`). Só a janela de recuperação, com o
mascote grande, mostra o SVG original.
