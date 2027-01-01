<p align="center">
  <img src="docs/assets/hero.webp" alt="O mascote do DMChat, um balão de conversa com olhos, vê um comentário pedindo o guia, dá um pulo e entrega uma mensagem direta com o link." width="100%">
</p>

<h1 align="center">DMChat</h1>

<p align="center">
  <strong>Comentou, recebeu o link.</strong><br>
  Alguém comenta a sua palavra-chave no Instagram e recebe o seu link por mensagem direta.<br>
  Código aberto, leve e rodando no seu próprio servidor.
</p>

<p align="center">
  <a href="https://github.com/mateusfonsek/open-dmchat/releases"><img src="https://img.shields.io/github/v/release/mateusfonsek/open-dmchat?style=flat-square&color=18181b&label=release" alt="Latest release"></a>
  <a href="https://github.com/mateusfonsek/open-dmchat/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/mateusfonsek/open-dmchat/ci.yml?branch=main&style=flat-square&color=18181b&label=tests" alt="Test status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/mateusfonsek/open-dmchat?style=flat-square&color=18181b" alt="AGPL-3.0 license"></a>
</p>

<p align="center">
  <a href="https://mateusfonsek.github.io/open-dmchat/"><strong>Testar a demonstração</strong></a> &nbsp;·&nbsp;
  <a href="#instalar">Instalar</a> &nbsp;·&nbsp;
  <a href="docs/install.pt-BR.md">Guia de instalação</a> &nbsp;·&nbsp;
  <a href="CHANGELOG.md">Novidades</a> &nbsp;·&nbsp;
  <a href="README.md">English</a>
</p>

<br>

**A alternativa ao ManyChat de código aberto e que é sua de verdade.** Transforme comentários em conversas a qualquer hora do dia, sem mensalidade e sem limite de contatos.

<img src="docs/assets/demo.webp" alt="Criando uma automação: escolher o post, digitar a palavra-chave, escrever a mensagem enquanto a prévia acompanha, e publicar." width="100%">

## Por que o DMChat

- **É leve.** O Postgres é o único serviço de que ele precisa. Tudo junto usa cerca de 55 MB de memória em repouso.
- **Instala com dois arquivos.** Imagens prontas para servidores Intel, AMD e ARM. Nada para compilar.
- **Você vê a conversa antes de todo mundo.** A prévia acompanha cada tecla.
- **Ele sabe a hora de ficar quieto.** Se você responder alguém pessoalmente, o DMChat sai de cena pelo tempo que você escolher.
- **Ele conta o que aconteceu.** Cada execução é uma linha do tempo, e a mensagem que falhou diz o motivo.
- **Usa a API oficial do Instagram.** Sem raspagem, sem robô de navegador, e ele nunca vê a sua senha.

## Por dentro

<table>
  <tr>
    <td width="50%"><img src="docs/assets/feature-editor.webp" alt="O editor: uma prévia no celular ao lado de cinco passos numerados"><br><strong>Cinco passos, uma prévia.</strong> Curtir o comentário, responder em público, dar boas-vindas, pedir para seguir, enviar o link. Ligue só o que quiser.</td>
    <td width="50%"><img src="docs/assets/feature-run.webp" alt="Uma execução como linha do tempo de passos e mensagens"><br><strong>Cada execução, passo a passo.</strong> Quem comentou, o que foi enviado e o motivo quando algo não foi.</td>
  </tr>
  <tr>
    <td><img src="docs/assets/feature-held.webp" alt="Eventos retidos, com contatos pausados e um botão para retomar"><br><strong>Você está sempre no controle.</strong> Quem você respondeu pessoalmente fica pausado até você decidir.</td>
    <td><img src="docs/assets/feature-phone.webp" alt="A lista de automações e o editor em dois celulares"><br><strong>Tudo pelo celular.</strong> Crie, publique, pause e acompanhe de onde estiver, em português ou inglês.</td>
  </tr>
</table>

## Instalar

Você precisa de um servidor com Docker, um endereço apontando para ele e um [app da Meta só seu](docs/install.pt-BR.md#4-criar-o-app-da-meta).

```sh
mkdir dmchat && cd dmchat
base=https://raw.githubusercontent.com/mateusfonsek/open-dmchat/v0.3.0
curl -fsSLo compose.yml "$base/compose.self-host.yml"
curl -fsSLo .env "$base/.env.self-host.example"

# preencha o .env e então
docker compose up -d --wait
```

O [guia de instalação](docs/install.pt-BR.md) vai passo a passo, do servidor vazio ao primeiro comentário respondido, e gera as configurações aleatórias para você.

> [!IMPORTANT]
> **Leia antes de começar.** O Instagram exige que cada instalação tenha o próprio app da Meta, e criá-lo é a parte mais demorada. Até a Meta revisar esse app, só entram as contas do Instagram que você adicionar como testadoras. Quem comenta não precisa ser testador.

## Como funciona

<img src="docs/assets/how-it-works.pt.webp" alt="Alguém comenta a sua palavra-chave; o DMChat curte e responde em público; envia uma mensagem direta com um botão; pede para seguir, só se a pessoa ainda não segue; e entrega o seu link." width="100%">

A curtida, a resposta pública e o pedido para seguir são opcionais. As mensagens esperam em uma fila que mantém um ritmo estável por conta do Instagram, e um comentário avisado duas vezes pelo Instagram é respondido uma vez só.

## O que vem por aí

Hoje o DMChat cobre o caminho inteiro, do comentário ao link. As próximas ideias são respostas a stories, palavras-chave em mensagens diretas, contagem de cliques, caixa de entrada e editor visual de fluxos. [Conte qual você precisa](https://github.com/mateusfonsek/open-dmchat/issues): é isso que define o que vem primeiro.

## Contribuir

Relatos de erro, traduções e pull requests são bem-vindos. Comece pelo [`CONTRIBUTING.md`](CONTRIBUTING.md) (em inglês; issues em português também valem).

Se o DMChat for útil para você, uma estrela ajuda outras pessoas a encontrá-lo.

## Licença

[AGPL-3.0](LICENSE). Você pode usar, alterar e hospedar o DMChat livremente. Se oferecer uma versão alterada a outras pessoas pela internet, compartilhe as suas mudanças com elas.

<sub>O DMChat é um projeto independente, sem vínculo com a Meta ou o Instagram.</sub>
