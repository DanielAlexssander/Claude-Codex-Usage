# Mascotes do Claude por estado

Arquivos `*-fluid.svg` ("extended") de <https://github.com/Harriszed/mascot-studio>, commit
`ed7fc7fba7da023bb948fbcf7893383fec0a078b`, sem alterações.

`task-done.svg` é a exceção: uma animação montada com os quadros de `done-fluid.svg` e
`greeting-fluid.svg` do mesmo commit, em repetição, com um balão de "pronto" acrescentado.

`out-of-usage.svg` (o uso da conta acabou) também é montado: poses de `task-done.svg` com uma bateria que
acaba, desenhada para este app.

O repositório de origem **não concede licença** de código aberto nem de uso comercial, e o personagem
pertence à Anthropic. Antes de distribuir o app com estes arquivos, confirme se pode usá-los.
Sem um deles, o app mostra o logo do Claude no lugar.

Os cartões não tocam estes arquivos direto: as dezenas de animações de cada um ocupariam a página o tempo todo.
Eles usam as tiras de `tiras/` (um quadro ao lado do outro) e os tempos de `src/lib/mascot-frames.ts`, os dois
gerados a partir daqui (mudou um SVG? rode `node scripts/mascot-strips.cjs`). Só a janela de recuperação, com o
mascote grande, mostra o SVG original.
