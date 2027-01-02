# Claude + Codex Usage

Widget de desktop (Windows e macOS) que mostra o uso do **Claude Code** em qualquer assinatura do Claude (individual **Pro**/**Max** ou organizacional **Team**/**Enterprise**) e, no mesmo app, o uso do **Codex** conectado ao ChatGPT. Um ícone animado fica no canto da tela; ao clicar, abre o painel com o uso atualizado. Alterne entre as duas IAs com o botão **⇄** ou com **PgUp**.

**[Baixar a última versão](https://github.com/DanielAlexssander/Claude-Codex-Usage/releases/latest)**: `Claude-Codex-Usage.exe` no Windows (roda sem instalar) ou o `.dmg` no macOS. O app não tem assinatura digital, então o sistema pode pedir confirmação na primeira vez (veja [Problemas comuns](#problemas-comuns)).

![Painel, nos temas escuro e claro](docs/preview-painel.png)
![Painel no estilo ilha](docs/preview-painel-ilha.png)
![Widget](docs/preview-widget.png)
![Janela de agentes](docs/preview-terminais.png)

## O que aparece

| Fonte | Dados |
|---|---|
| **Limites do plano** (API OAuth do Claude Code, a mesma do comando `/usage`) | Sessão atual (janela de 5h) com % usado e horário do reset. Limite semanal de todos os modelos. Limites semanais por modelo (Opus, Sonnet etc.). Uso extra pago (créditos/mês). Projeção de quando você atinge 100% no ritmo atual. Marcador de "ritmo linear" em cada barra |
| **Conta** (`/api/oauth/profile`) | Nome, e-mail, organização (quando houver), plano e tier (5×/20× no Max, tipo de seat no Team/Enterprise) |
| **Logs locais** (`~/.claude/projects/**/*.jsonl`) | Tokens por tipo (entrada, saída, cache) e por modelo. Projetos mais usados. Sessões ativas. Gráfico de 14 dias e mapa de calor dia × hora. Ritmo em tokens/min. Custo equivalente em API (estimativa) |
| **Codex** (`~/.codex/sessions/**/*.jsonl` e `auth.json`) | Limites de 5h e semanal com % usado e horário do reset, nome, e-mail e plano da conta ChatGPT, tokens, atividade, modelos e projetos. Veja [Modo Codex](#modo-codex) |

Também tem:

- **Notificações nativas** ao passar de 75% ou 90% (limiares configuráveis). No limite próprio do Fable, a notificação sugere usar Opus/Sonnet no que não precisar dele.
- **Avisos da sessão de 5h:** "faltam 15 min para reiniciar" e "sessão reiniciada, pode voltar a usar" (só quando a sessão tinha passado do primeiro limiar).
- **Ritmo semanal:** quanto dá para usar por dia útil até o reset semanal (sábado e domingo não contam) e aviso de "acima do ritmo".
- **Status do Claude:** consulta `status.claude.com` a cada 5 min. Com instabilidade, aparece um aviso no painel e um ponto pulsante no widget.
- **Atalho global:** `Ctrl + Alt + U` (`⌘⌥U` no macOS) abre e fecha o painel.
- **Dois estilos de widget:** o **círculo** flutuante, que você arrasta para onde quiser, ou a **ilha**, uma pílula preta no estilo da Ilha Dinâmica do iPhone, centralizada no topo, na base ou numa lateral da tela. Fechada, a ilha mostra a logo e o % e deixa os cliques passarem para o que está embaixo. Ao parar o mouse em cima, ela se expande com os limites de sessão e semana e os botões Alternar, Atualizar, Agentes, Painel e Ajustes. Escolha em **Configurações → Widget flutuante**.
- **Dois estilos de painel:** o **clássico** ou a **ilha**. No estilo ilha, uma pílula preta se abre no topo do painel com os anéis da sessão e da semana, encolhe quando você rola a lista e volta ao clicar nela; as abas viram uma barra flutuante. Em **Configurações → Painel** dá para escolher a posição (topo ou base), o limite em destaque, se ela abre sozinha ou só ao clicar e a cor (preta ou a da IA).
- **Claude e Codex no mesmo app:** o botão **⇄** do painel ou a tecla **PgUp** (configurável) alternam a IA exibida no painel, no widget e na bandeja.
- **Modo apresentação:** o widget some quando outro app está em tela cheia ou apresentando (Windows) e não aparece em compartilhamento de tela, gravações e prints (Windows 10 2004+ e macOS).
- **Ícone na bandeja** (Windows) ou na barra de menus (macOS) com o percentual.
- **Iniciar com o sistema.**
- **Aviso de versão nova**, com a opção de [atualizar sozinho](#atualizações) (Windows).
- **Tema claro/escuro** seguindo o sistema, com opção de forçar um dos dois. Cada IA tem a sua cor: laranja para o Claude e azul para o Codex.
- **Animações:** anel com halo pulsante, contador animado, gráficos com transição e opção de reduzir movimento.

## Atualizações

O app consulta a página dele no GitHub (o arquivo `versao.json` da última versão) ao abrir e a cada 6 h. Quando sai uma versão nova, chega uma notificação do sistema e aparece um aviso no painel, na janela de agentes e na dica do ícone da bandeja. **Depois** esconde o aviso daquela versão. Em **Configurações → Versão do app**:

- **Procurar agora** consulta na hora; **Atualizar agora** instala a versão nova.
- **Avisar quando houver versão nova** (ligado por padrão) controla a consulta automática.
- **Atualizar sozinho** (desligado por padrão, só no Windows) baixa a versão nova assim que ela sai e troca o app quando o painel e a janela de agentes estiverem fechados.

Para atualizar, o app baixa o `.exe` deste repositório, confere o tamanho e o SHA-256 publicados com a versão, testa se o arquivo novo abre, troca pelo atual com o mesmo nome e se abre de novo. Os [terminais dentro do app](#terminais-dentro-do-app) continuam rodando. Se algo falhar, a versão atual fica como estava. A pasta do `.exe` precisa permitir gravação: numa pasta protegida, baixe pela página. No macOS o app só avisa e abre a página.

O SHA-256 garante que o arquivo é o que está publicado, não quem o publicou: como o `.exe` não é assinado, a confiança é na conta do GitHub deste repositório.

As versões até a 1.7.3 não têm o aviso: a partir delas, baixe a nova uma vez pela página.

## Modo Codex

### Alternar Claude e Codex

Use o botão **⇄** no cabeçalho do painel, ou pressione **PgUp** em qualquer aplicativo. A seleção é compartilhada entre as janelas e salva entre execuções. Em **Configurações → Claude / Codex**, clique no atalho e pressione a nova tecla ou combinação. Esc cancela; o botão PgUp restaura o padrão. Se outra aplicação já usa o atalho, o painel avisa para escolher outra combinação.

Claude usa o tema laranja; Codex usa o azul e a logo do ChatGPT. Os temas claro, escuro e do sistema continuam disponíveis. O anel do widget usa a cor da IA até 90% de uso e fica vermelho apenas acima de 90%.

### De onde vêm os dados

O Codex não tem API de uso, então o app lê os eventos das sessões em `~/.codex/sessions` (ou `CODEX_HOME/sessions`) a cada 30 segundos. Tokens, atividade, modelos e projetos usam esses logs; custos de API não são estimados para o Codex. A leitura não modifica credenciais nem sessões.

Os limites de 5 horas e semanal refletem o **último registro local**, com aviso quando estiver antigo. Abra e use o Codex conectado ao ChatGPT para produzir esses registros.

**Janela vencida:** sem uso do Codex, o último registro continua no log com um horário de reset que vai ficando no passado. Quando esse horário passa, o app mostra a janela em **0%, sem horário de reset** (no painel, "sem reset informado"), em vez de uma contagem travada em "0s". A próxima janela só começa no próximo uso, e os valores reais voltam a aparecer assim que o Codex gravar um novo registro.

### Perfil da conta

O painel do Codex mostra nome, e-mail, iniciais e plano no mesmo layout do Claude. Os campos de perfil são lidos do login local em `CODEX_HOME/auth.json` (ou `~/.codex/auth.json`) e atualizados a cada ciclo de leitura. Apenas nome, e-mail e plano são enviados à interface. Se esse arquivo ou os dados de perfil não estiverem disponíveis, o painel mostra uma identificação genérica da conta.

## Janela de agentes

Mostra, lado a lado, todos os **Claude Code** e **Codex** abertos em terminais: a tela de cada um, a pasta, o assunto e se está **trabalhando**, **aguardando você** (um pedido de permissão ou aprovação) ou **parado**. Um Claude que ainda faz uma pergunta antes de começar (confiar na pasta, entrar na conta) também aparece, como aguardando você. Abra pelo botão de terminal no cabeçalho do painel ou por **Ver agentes**, no menu da bandeja. A janela abre maximizada; fechá-la não encerra o app.

- **Ordem:** alfabética, pelo nome do projeto (a pasta do terminal). No mesmo projeto, o Claude vem antes do Codex. No canvas, a ordem vale dentro de cada grupo. Terminais do mesmo repositório são marcados com a mesma cor.
- **Grade ou Canvas:** o canvas é uma área livre com um grupo para o Claude e outro para o Codex, e linhas entre os terminais do mesmo projeto (animadas enquanto algum deles trabalha). Arraste o fundo para andar, use a roda do mouse para aproximar, arraste cartões ou o título de um grupo para reposicionar. **Ajustar** enquadra tudo; **Organizar** desfaz as posições arrastadas e volta à ordem alfabética.
- **Botão direito num cartão** (ou Shift+F10): abrir, ir para a janela do terminal, trazer para o app, marcar como visto, abrir outro terminal na mesma pasta (Claude, Claude Chrome, Claude Code Mode ou qualquer conta do Codex), abrir a pasta do projeto, copiar o caminho dela e encerrar (pede confirmação).
- **Encerrar** termina a IA e fecha também o terminal em que ela rodava (`cmd`, PowerShell ou bash). Um script que chamou a IA não é interrompido: nesse caso a janela fica aberta e o app avisa.
- **Usar um terminal:** clique num cartão (ou Enter). Nos abertos pelos comandos `claude` e `codex` aparece o terminal completo, com histórico, cores, seleção e mouse; nos outros, um espelho da parte visível da tela (veja [abaixo](#terminais-dentro-do-app)). Nos dois, o que você digita vai para a IA. **Shift+Enter** quebra a linha; com um trecho selecionado, Ctrl+C copia. No terminal completo, um clique num link `http` ou `https` abre o navegador, sem perguntar.
- **Mascotes do Claude e do Codex:** o ícone de cada terminal mostra o que ele está fazendo: dormindo quando está parado, chamando você quando espera uma resposta, com uma bateria vazia quando o uso da conta acabou e, trabalhando, a ferramenta em uso.
- **Terminou e você ainda não viu:** quando a IA termina uma tarefa, o cartão fica com o contorno verde pulsando e a etiqueta **Terminou**, e o mascote pula e acena. Some ao abrir o terminal no app, ou quando a IA volta a trabalhar ou a perguntar. O que o Claude terminou com esta janela fechada também aparece. Enquanto o Claude espera um comando que deixou rodando em segundo plano, ele continua como trabalhando (um servidor deixado aberto conta como um desses comandos). Quando o Claude só compacta sozinho a conversa de um terminal parado, isso não conta como tarefa. No Codex, o estado vem da linha de andamento e do título do terminal, porque ele esconde a linha enquanto escreve a resposta.
- **Uso esgotado:** quando a conta chega ao limite no meio de uma tarefa, o cartão mostra **Uso esgotado** (e não **Terminou**), com a hora em que o uso volta, se ela for conhecida. No Claude ela vem do aviso da própria conversa; no Codex, do último registro local da conta.
- **Continua sozinho (só no Claude):** quando o Claude para perto do limite e agenda a continuação (inclusive com agentes em segundo plano), o cartão mostra **Continua sozinho**, com a hora, em vez de **Terminou**. Se a continuação for cancelada, volta a **Uso esgotado**. **Trazer para o app**, **Encerrar** e **Salvar e fechar todos** encerram a IA e, com isso, cancelam a continuação agendada.
- **Uso da conta:** com um terminal ampliado, a barra de cima mostra, ao lado de **Encerrar**, quanto da sessão de 5h e do limite semanal já foi usado na conta daquele terminal (Claude, Codex, Codex 1, 2 ou 3). Pare o cursor em cima para ver quando reinicia; com o limite cheio, a hora em que o uso volta aparece ao lado (e, no painel, junto do plano da conta do Codex). No Codex vale o último registro local da conta.
- **Teclas do app no terminal ampliado:** **F11** tela cheia, **Shift+Esc** volta, **Ctrl+PageUp** e **Ctrl+PageDown** trocam de terminal.
- **Tela cheia:** botão **Tela cheia** ou **F11**. Com um terminal ampliado, só ele fica na tela.
- **Filtros:** Todos, Trabalhando, Aguardando você e Parados.
- **Salvar e Salvos:** **Salvar** guarda **todos** os terminais abertos, sem limite de quantidade, com nome ou só com a data (o que ainda não tem conversa volta como um terminal novo na mesma pasta; só fica de fora uma conta do Codex que o app não abre, e ele avisa); **Salvar e fechar todos** guarda e fecha, perguntando antes se alguma IA ainda trabalha ou espera você. Se não dá para saber qual é a conversa de um terminal, ele é salvo mas continua aberto. Em **Salvos**, abra o conjunto inteiro ou um terminal só, quantas vezes quiser, renomeie ou apague. O Claude apaga conversas antigas (depois de 30 dias, por padrão: `cleanupPeriodDays`), e então abrir o salvo avisa que a conversa não existe mais.
- **Foco nesta janela:** ao abrir um terminal pelo botão direito, pelos **Salvos**, pelo **Reabrir todos** ou pela aba **Projetos** do painel, a janela do terminal é minimizada assim que abre e esta continua na frente. Para vê-la, use **Ir para o terminal** ou a barra de tarefas. O menu **Abrir com IA** do Explorer não muda: o terminal abre na frente.
- **Ir para o terminal:** traz a janela do terminal para a frente.
- **Abas:** cada aba do Windows Terminal aparece como um cartão, mas **Ir para o terminal** não troca de aba. Se o terminal estiver em outra aba, troque na janela.

O app só digita num terminal o que você digita com ele ampliado. A leitura e o controle são só no Windows, e um terminal aberto como administrador só funciona se o app também for.

### Terminais dentro do app

Com a opção **Terminais dentro do app** ligada (o padrão), os comandos `claude`, `codex`, `codex1`, `codex2` e `codex3` digitados em qualquer terminal passam antes pelo app, na ideia do `tmux`: a IA roda num processo em segundo plano, e a janela em que você digitou e a do app mostram **o mesmo** terminal.

- **Um lugar por vez:** o tamanho é o do lugar em uso; o outro mostra um aviso e volta com qualquer tecla.
- **Fechar a janela do Windows encerra a IA**, e o terminal sai do app. Fechar o app não encerra nada.
- **Terminais que já estavam abertos**, ou abertos pelo caminho completo do programa, só podem ser espelhados. **Trazer para o app** encerra a IA (com Ctrl+C, só quando está parada) e retoma a mesma conversa no app. Ele fica com a etiqueta **sem janela** até você usar **Abrir janela**; para terminar, use **Encerrar**.
- **Sem passar pelo app:** comandos que não abrem a interface (`claude -p`, `codex exec`, `claude mcp`…), terminais de administrador e qualquer comando com `CLAUDE_CODEX_USAGE_DIRECT=1`. Se o app não conseguir abrir o processo, a CLI abre direto.

Para isso o app grava os comandos em `%LOCALAPPDATA%\com.claudeusage.widget\bin` e põe essa pasta no início do PATH do **seu usuário**, sem administrador. O PATH de antes fica em `%LOCALAPPDATA%\com.claudeusage.widget\path-anterior.txt`. Vale para os terminais abertos depois disso. Desligar a opção, em **Configurações → Sistema**, tira a pasta do PATH; **desligue-a antes de apagar o app**.

## Terminais depois de uma queda de luz

Enquanto o app está aberto, ele anota a cada minuto quais terminais do Claude Code e do Codex estão abertos. Quando o computador desliga e o app volta a abrir, ele **pergunta se você quer reabri-los**. Com **Sim**, todos voltam na mesma pasta, conta e conversa (`claude --resume`, `codex resume`), com o de atividade mais recente por último. As janelas são minimizadas assim que abrem e ficam na barra de tarefas. O modo Chrome e o code mode são mantidos; outras opções de linha de comando, não.

- O conjunto também fica em **Salvos**, na janela de agentes, mesmo respondendo **Não** (são mantidos os 10 automáticos mais recentes; os que você renomear não contam nem saem).
- Para a pergunta aparecer sozinha, deixe ligados **Reabrir terminais após queda de luz** e **Iniciar com o Windows**, nas configurações. **Não** descarta a lista.
- Um terminal aberto há menos de um minuto pode não ter sido anotado.
- Com a opção desligada, ou se você saiu do app antes de desligar, o painel e a janela de agentes mostram a lista com **Reabrir todos** e **Descartar**.
- Um pedido que estava em andamento não continua sozinho: a conversa volta e você pede para continuar.

## Botão direito do Windows

Em **Configurações → Botão direito do Windows**, ligue **Abrir com IA**. Pastas, o fundo de uma pasta aberta e unidades ganham o submenu **Abrir com IA**, que abre o terminal já no diretório clicado:

- **Claude**: `claude`;
- **Claude Code Mode**: `claude` com `CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1`;
- **Claude Chrome**: `claude --chrome`;
- **Codex**, **Codex 1**, **Codex 2** e **Codex 3**: uma opção para cada conta (`codex`, `codex1`, `codex2`, `codex3`).

Caminhos de rede (`\\servidor\pasta`) não são aceitos: mapeie a pasta como unidade.

### Windows 11: primeiro nível do menu

O primeiro nível do menu do Windows 11 só aceita pacotes assinados, por isso o `.exe` traz uma extensão própria. Ligar a chave instala, sem modo de desenvolvedor:

- o pacote **Claude + Codex Usage (botão direito)** (aparece em Configurações → Aplicativos), com os arquivos em `%LOCALAPPDATA%\com.claudeusage.widget\menu\`;
- o certificado autoassinado desse pacote, em **Pessoas Confiáveis** (nunca nas autoridades raiz). O Windows pede autorização (UAC) para confiar nele no computador. A chave privada é apagada no build, logo depois de assinar o pacote.

Se a instalação falhar ou a autorização for negada, fica o menu de registro (abaixo) e o cartão mostra o motivo. Se o menu não aparecer depois de ligar, reinicie o Explorer. Se um clique no menu não abrir nada, o motivo fica em `%LOCALAPPDATA%\com.claudeusage.widget\erro.log`.

Se a chave já estava ligada pelo menu de registro, o cartão oferece **Passar para o primeiro nível**. Ao atualizar o app, a extensão instalada é atualizada sozinha no próximo início, sem pedir autorização de novo.

### Windows 10, ou sem a extensão

As entradas são gravadas só em `HKEY_CURRENT_USER`, sem administrador; no Windows 11 ficam em **Mostrar mais opções** (ou Shift + botão direito).

### Como remover

Antes de desligar, feche os terminais abertos por este menu: os do primeiro nível podem fechar junto com a extensão.

Desligue a chave: saem o pacote, o certificado e os arquivos (se o certificado estiver no computador, o Windows pede autorização). Se a autorização for negada, o cartão avisa que o certificado continua confiável e oferece **Concluir remoção**. **Desligue a chave antes de apagar ou desinstalar o app**; o desinstalador não remove a extensão.

Se o app já foi apagado: desinstale **Claude + Codex Usage (botão direito)** em Configurações → Aplicativos, apague o certificado **Claude Codex Usage** em Pessoas Confiáveis (`certlm.msc` para o do computador, `certmgr.msc` para o do usuário) e a pasta `%LOCALAPPDATA%\com.claudeusage.widget\menu\`.

## Privacidade: tudo é local

- O app só **lê** o login que o Claude Code já salvou: `%USERPROFILE%\.claude\.credentials.json` no Windows, Keychain "Claude Code-credentials" no macOS. Ele nunca grava esse token. Quando o login expira, o app abre o próprio Claude Code em segundo plano, sem janela, por alguns segundos, e é ele que renova; dá para desligar em **Configurações → Renovar login automaticamente**.
- As chamadas de rede do app são para `api.anthropic.com` (`/api/oauth/usage` e `/api/oauth/profile`), a mesma que o próprio Claude Code faz, e para a página pública `status.claude.com/api/v2/summary.json` (sem credencial; dá para desligar nas configurações) e, para saber se há [versão nova](#atualizações) e baixá-la, para `github.com` (sem credencial nem dados seus; também dá para desligar). Se a versão tiver saído sem o `versao.json`, a consulta usa `api.github.com`. Não existe servidor intermediário.
- No modo Codex o app só **lê** os logs de sessão e o `auth.json` locais do Codex, e envia à interface apenas nome, e-mail e plano. Tokens e credenciais nunca saem do back-end, e o Codex não gera nenhuma chamada de rede.
- Só enquanto a [janela de agentes](#janela-de-agentes) está aberta (e não minimizada), o app lê a tela visível dos terminais do Claude Code e do Codex, e envia ao terminal ampliado o que você digita. O conteúdo das telas e o que é digitado ficam apenas na memória: não vão para disco, log nem rede.
- Os [terminais dentro do app](#terminais-dentro-do-app) guardam as últimas 10.000 linhas na memória do processo de cada um, até a IA ser encerrada. Só o seu usuário, nesta máquina, consegue se conectar a eles.
- Para reabrir terminais depois de uma queda de luz, o app lê os arquivos de sessão em `~/.claude/sessions`, a primeira linha dos registros em `CODEX_HOME/sessions`, os argumentos e as variáveis `CODEX_HOME` e `CLAUDE_CODE_EXPERIMENTAL_CODE_MODE` dos processos do Claude e do Codex. Guarda em `terminais.json`, na pasta de configurações, só pasta, identificador da conversa, assunto, conta, modo e hora da última atividade.
- Os terminais salvos ficam em `salvos.json`, na pasta de configurações: só pasta, conta, assunto, modo, identificação da conversa e hora da última atividade de cada terminal, além da data do salvo e do nome que você der, sem conteúdo.
- A janela de agentes segue a opção **Aparecer em transmissão de tela**: por padrão, não aparece em compartilhamentos, gravações nem prints.
- Configurações e cache ficam em `%APPDATA%\com.claudeusage.widget` (Windows) ou `~/Library/Application Support/com.claudeusage.widget` (macOS).

## Requisitos de uso

1. Claude Code instalado e **logado com sua conta Claude** (rode `claude` uma vez e faça login). Funciona com contas pessoais e de organização.
2. *(opcional)* Codex conectado ao ChatGPT neste computador, para o modo Codex.
3. Windows 10 (versão 1809 ou mais nova) ou 11, com o Microsoft Edge WebView2 Runtime, que já vem no Windows 11 e na maioria dos Windows 10 atualizados. Nada mais precisa ser instalado: o .exe já inclui o runtime do Visual C++. No macOS, versão 11 ou mais nova.

> O token OAuth expira mais ou menos a cada hora, e o Claude Code renova sozinho quando está em uso. Se você ficar horas sem usá-lo, o app o abre em segundo plano para renovar o login. Se isso falhar ou estiver desligado, o painel mostra a última leitura e avisa; basta abrir o Claude Code para o app voltar a atualizar.

## Como gerar o executável

### Windows (um único `.exe`)

```powershell
powershell -ExecutionPolicy Bypass -File .\build-windows.ps1
```

O script instala o que faltar via `winget` (Node.js, Rust e VS Build Tools C++) e compila. A saída fica em `release\`:

- `Claude + Codex Usage.exe`: executável único (~11 MB), roda sem instalar.
- `Claude + Codex Usage_<versão>_x64-setup.exe` / `.msi`: instaladores, opcionais.

Para testar uma mudança, `.\build-windows.ps1 -Rapido` (ou `npm run app:rapido`) usa o perfil `rapido`: sem LTO, recompila em bem menos tempo e gera `src-tauri\target\rapido\claude-usage.exe`, maior que o publicado, sem tocar em `release\`. Feche o app normal antes de abrir essa cópia (só uma roda por vez). Ela se registra como o app de verdade (iniciar com o sistema, menu de contexto): depois do teste, abra o normal uma vez.

A extensão do menu do Windows 11 é gerada antes por `build-extensao.ps1` (o `build-windows.ps1` já o chama) e vai dentro do `.exe`. Ela precisa do Windows SDK (`makeappx.exe` e `signtool.exe`, instalados junto com o Build Tools); sem ele o app é gerado sem a extensão e usa o menu de registro. Os comandos `claude` e `codex` interceptados são gerados por `build-terminal.ps1`, também embutidos no `.exe`. Se for compilar com `npx tauri build`, rode os dois scripts antes.

### macOS

```bash
./build-macos.sh   # gera .app e .dmg universais (Apple Silicon + Intel)
```

### Pelo GitHub Actions

O workflow `.github/workflows/build.yml` gera os pacotes de Windows e macOS. Para só gerar, use **Actions → Build (Windows + macOS) → Run workflow**. Uma tag `v*` também **publica a release**, e é ela que faz o app avisar quem já o usa; os instaladores NSIS/MSI só saem no "Run workflow". Um push na `main` que mexa nas dependências, na versão ou no próprio workflow só grava o cache do Rust, para as tags seguintes compilarem mais rápido: não publica nada.

Antes de criar a tag, ponha a mesma versão em `src-tauri/Cargo.toml` e no `package.json`. O workflow para se a tag for diferente.

## Problemas comuns

**`CRYPT_E_NO_REVOCATION_CHECK` / `SSL connect error` ao compilar.** Algumas redes corporativas bloqueiam a consulta de revogação de certificados que o `cargo` faz no Windows. O `build-windows.ps1` já desliga essa consulta (`CARGO_HTTP_CHECK_REVOKE=false`). Se você compilar manualmente, rode `$env:CARGO_HTTP_CHECK_REVOKE="false"` antes ou crie `%USERPROFILE%\.cargo\config.toml` com:

```toml
[http]
check-revoke = false
```

**Os instaladores falham, mas o .exe foi gerado.** O empacotamento baixa o NSIS e o WiX da internet. Use `.\build-windows.ps1 -SemInstalador` para gerar só o executável portátil.

**O app não abre e não aparece no Gerenciador de Tarefas.** Veja se existe `%LOCALAPPDATA%\com.claudeusage.widget\erro.log`:
- **Não existe:** o Windows impediu o .exe de rodar (SmartScreen, Controle Inteligente de Aplicativos ou antivírus da TI, porque o .exe não tem assinatura digital). Clique com o botão direito no .exe → Propriedades → marque "Desbloquear", ou peça liberação à TI.
- **Existe:** a última linha diz o motivo e a memória livre no momento. Sem o WebView2 ou com erro na abertura, o app agora mostra uma mensagem em vez de sumir.

**"Este computador não tem o Microsoft Edge WebView2 Runtime".** O app oferece abrir a página de download da Microsoft. O instalador (`*-setup.exe`) instala o WebView2 sozinho; o .exe portátil não.

**Ao ligar o PC abre "localhost se recusou a se conectar".** O Windows estava iniciando a versão de desenvolvimento (`npm run tauri dev`). Feche-a pela bandeja e abra o `release\Claude + Codex Usage.exe` uma vez: ele corrige o registro de inicialização.

**O app mostra "Sem conexão" em rede corporativa.** O app usa o repositório de certificados do Windows/macOS (inclui a CA corporativa) e o proxy configurado no sistema. Se o proxy usar script PAC, defina `HTTPS_PROXY` nas variáveis de ambiente do usuário.

## Desenvolvimento

```bash
npm install
npm run dev        # interface no navegador com dados de demonstração (http://localhost:1420)
npm run app:dev    # app completo (Tauri) com hot-reload
npx tsc --noEmit   # tipos da interface
node --test tests/*.test.cjs   # testes da interface
cargo test --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/shell-ext/Cargo.toml   # menu do Windows 11 (só carrega a DLL)
cargo test --manifest-path src-tauri/terminal-host/Cargo.toml   # comandos interceptados
```

No modo navegador dá para simular estados pela URL: `?view=widget&five=92`, `?view=panel&error=auth`, `?view=panel&plan=team` (conta de organização; o padrão é uma conta individual Max), `?view=monitor&n=9` (terminais), `?view=panel&update=1` (versão nova).

Para inspecionar o que o back-end está lendo, rode com `CLAUDE_USAGE_DEBUG=1`. O snapshot completo sai no stderr a cada ciclo.

### Arquitetura

```
src-tauri/ (Rust, dentro do mesmo executável)
  credentials.rs   lê o token OAuth do Claude Code (arquivo / Keychain / env)
  api.rs           /api/oauth/usage e /profile, com User-Agent do claude-cli
  local_stats.rs   leitura incremental dos .jsonl (offset por arquivo, dedup por message.id+requestId)
  poller.rs        loop: logs a cada 30s, API no intervalo configurado, backoff em 429, notificações
  windows.rs       widget/painel: posição por monitor, área útil, arrastar, auto-ocultar
  tray.rs          ícone/menu da bandeja, tooltip com %
  updates.rs       versão nova no GitHub; updates/ baixa, confere, troca o .exe e reabre
  codex.rs         leitura incremental de ~/.codex/sessions (limites, tokens, perfil do auth.json)
  context_menu.rs  chave "Abrir com IA": extensão do Windows 11 ou menu de registro
  sessions.rs      terminais abertos: projeto, estado, tela
  console*.rs      processo auxiliar que lê a tela e digita no console
  recovery/        anota os terminais abertos e pergunta se deve reabri-los depois de uma queda de luz
  intercept.rs     instala os comandos claude e codex do app no PATH do usuário
  hosted*.rs       conexão com os terminais mantidos pelo app; adopt.rs traz os que só eram espelhados
  menu_extension.rs instala/remove o pacote, a DLL do menu e o certificado
src-tauri/shell-ext/ (crate própria) DLL do menu (IExplorerCommand) e AppxManifest.xml
src-tauri/terminal-host/ (crate própria) comandos interceptados e o processo que mantém cada terminal
src/ (TypeScript + CSS, sem framework; xterm.js no terminal ampliado)
  views/widget.ts  anel animado (sessão + semana), clique abre / arrastar move
  views/panel.ts   painel com abas: Visão geral, Atividade, Modelos, Projetos, Contas (Codex) e Configurações
  views/panel-island.ts   painel no estilo ilha: pílula, anéis e as opções dela
  views/panel-session.ts  cartão da sessão de 5h da Visão geral
  views/monitor*.ts janela de agentes: grade, canvas e terminal ampliado
  lib/provider.ts  escolhe o snapshot do Claude ou do Codex conforme a IA selecionada
  lib/normalize.ts interpreta o payload de uso de forma tolerante (campos novos aparecem sozinhos)
```

**Por que Tauri 2:** usa o WebView do sistema em vez de embutir um Chromium. O binário fica em ~11 MB e usa ~30–50 MB de RAM, contra 150 MB+ do Electron. A lógica fica em Rust nativo.

### Observações

- `/api/oauth/usage` é o endpoint usado pelo Claude Code, mas **não é documentado publicamente**. O parser aceita campos novos ou ausentes. Se a Anthropic mudar o formato, só `src/lib/normalize.ts` precisa de ajuste.
- O intervalo mínimo de consulta é 1 min (padrão 3 min). Ao receber 429, o app espera progressivamente até 15 min.
- O "custo eq. API" é só comparativo: na assinatura o valor é fixo.

### Logos

A marca do Claude fica em `src/assets/brand/claude-logo.svg` (opcionalmente `claude-logo-dark.svg` para o tema escuro). Detalhes em `src/assets/brand/LEIA-ME.md`. Os mascotes do Claude vêm do mascot-studio, que **não tem licença de uso**, e o do Codex é um desenho próprio de um personagem da OpenAI: veja `src/assets/mascot/LEIA-ME.md` e `src/assets/mascot-codex/LEIA-ME.md` antes de distribuir.
