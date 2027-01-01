# Instalar o DMChat

[English](install.md)

Do zero até um comentário respondido por mensagem direta, na ordem certa. Siga um
passo de cada vez: cada um depende dos anteriores. O app da Meta (passo 4) é a
parte mais demorada.

1. [Antes de começar](#1-antes-de-começar)
2. [Preparar a conta do Instagram](#2-preparar-a-conta-do-instagram)
3. [Preparar o servidor](#3-preparar-o-servidor)
4. [Criar o app da Meta](#4-criar-o-app-da-meta)
5. [Ligar o DMChat](#5-ligar-o-dmchat)
6. [Conectar o webhook](#6-conectar-o-webhook)
7. [Entrar](#7-entrar)
8. [Criar e testar uma automação](#8-criar-e-testar-uma-automação)

Algo deu errado? Veja os [Problemas comuns](#problemas-comuns).

## 1. Antes de começar

Você precisa de:

- **Um servidor** sempre ligado, com um IP público. 1 GB de memória basta para
  começar. Libere a entrada nas portas TCP 80 e 443, e na 22 se usar SSH.
- **Um endereço** para o DMChat, como `app.example.com`. Um subdomínio de um
  domínio que você já tem serve.
- **Uma conta do Instagram** que possa virar profissional.
- **Um perfil do Facebook**, o seu mesmo. Ele administra o app da Meta e nunca
  aparece para quem comenta. Não crie um segundo perfil para o projeto: a Meta
  permite um por pessoa e pode bloquear o outro.

No DNS do seu domínio, crie um registro **A** do endereço para o IP do servidor. Se
o seu serviço de DNS oferecer proxy para o tráfego, desligue, para que o DMChat
consiga emitir o próprio certificado HTTPS. Confira no seu computador:

```sh
dig +short app.example.com
```

O resultado precisa ser o IP do servidor.

## 2. Preparar a conta do Instagram

Faça isto no aplicativo do Instagram, no celular, em cada conta que o DMChat vai
atender.

1. Em **Configurações e atividade → Tipo de conta e ferramentas**, mude para conta
   profissional, empresa ou criador. Não precisa de Página do Facebook.
2. Em **Privacidade da conta**, confira se a conta é pública.
3. Permita que o DMChat envie mensagens: **Configurações e atividade → Mensagens e
   respostas a stories → Pedidos de contato → Ferramentas conectadas → Permitir
   acesso às mensagens**. Ligue essa opção.

> [!IMPORTANT]
> Não pule o item 3. Com a opção desligada, o DMChat ainda curte e responde os
> comentários, mas o Instagram recusa todas as mensagens diretas. Os nomes dos
> menus mudam conforme a versão: **Pedidos de contato** também pode se chamar
> **Controles de mensagens**. A opção pode estar desligada em uma conta que acabou
> de virar profissional.

## 3. Preparar o servidor

Entre no servidor e instale o Docker, se ainda não tiver. O Docker tem
[instruções para cada sistema](https://docs.docker.com/engine/install/). Na maioria
dos servidores Linux, como root:

```sh
curl -fsSL https://get.docker.com | sh
docker compose version
```

A versão precisa ser a v2.23.1 ou mais nova.

Agora baixe os dois arquivos do DMChat. O `compose.yml` diz o que rodar, e o `.env`
guarda as suas configurações. As imagens já vêm prontas, para amd64 e arm64.

```sh
umask 077
mkdir -p /opt/dmchat && cd /opt/dmchat
base=https://raw.githubusercontent.com/mateusfonsek/open-dmchat/v0.2.1
curl -fsSLo compose.yml "$base/compose.self-host.yml"
curl -fsSLo .env "$base/.env.self-host.example"
```

Gere os seis valores aleatórios. Isto preenche só os que ainda estão vazios:

```sh
for name in ACCESS_KEY WEBHOOK_VERIFY_TOKEN TOKEN_ENCRYPTION_KEY \
    POSTGRES_PASSWORD MIGRATOR_DB_PASSWORD APP_DB_PASSWORD; do
  sed -i.bak "s/^$name=\$/$name=$(openssl rand -hex 32)/" .env
done
rm .env.bak
```

Abra o arquivo com `nano .env` e coloque o seu endereço em `PUBLIC_URL`, como
`https://app.example.com`, sem barra no final. Salve com Ctrl+O e Enter, e saia com
Ctrl+X. Depois veja o que ainda falta:

```sh
grep -E '=$' .env
```

Devem aparecer exatamente estes três, que vêm da Meta no próximo passo:

```text
META_APP_ID=
META_APP_SECRET=
META_LOGIN_CONFIG_ID=
```

Um dos valores é a **chave de acesso**. O DMChat pede essa chave antes de tudo,
para que mais ninguém use o seu servidor. Mostre a chave e guarde no seu
gerenciador de senhas:

```sh
grep ^ACCESS_KEY= .env
```

O `.env` guarda senhas. Nunca publique nem cole esse arquivo em um chat.

## 4. Criar o app da Meta

Cada instalação tem o próprio app da Meta. Fique com o seu perfil do Facebook
aberto no mesmo navegador durante todo este passo.

### 4.1 Cadastrar-se como desenvolvedor

Pule se você já tem acesso ao Painel de Apps.

1. Abra [developers.facebook.com](https://developers.facebook.com) e clique em
   **Começar** (Get Started).
2. Aceite os termos, confirme o celular e o email com os códigos que a Meta enviar
   e escolha uma ocupação.

### 4.2 Criar um portfólio empresarial

O app precisa pertencer a um portfólio empresarial, e a conta do Instagram também.

1. Abra [business.facebook.com](https://business.facebook.com), abra o seletor de
   portfólios e crie um. Confirme o email que a Meta enviar. Se você já tem um para
   este projeto, use esse. Nunca use o de um cliente ou do trabalho: o app
   pertenceria a eles.
2. Nas configurações do portfólio, abra **Contas → Contas do Instagram →
   Adicionar** e entre com a conta do passo 2. Se outra conta do Instagram estiver
   aberta neste navegador, saia dela antes, ou você pode adicionar a conta errada.

Não é preciso verificar a empresa.

### 4.3 Criar o app

1. Abra a [página de criação de apps](https://developers.facebook.com/apps/creation/).
   Informe um nome e um email de contato.
2. Como caso de uso, escolha só o de **gerenciar mensagens e conteúdo no
   Instagram**. Um caso de uso não pode ser removido depois.
3. Como portfólio empresarial, escolha o do passo 4.2.
4. Termine de criar o app. Deixe-o sem publicar.

### 4.4 Adicionar as permissões

1. Abra **Casos de uso → API do Instagram → Personalizar**.
2. Abra **Configuração da API com login unificado**. Se cair na configuração com
   login do Facebook, saia dela: a Meta a considera obsoleta, e o DMChat não a usa.
3. Em **Permissões e recursos**, adicione estas quatro. As que mostram **Pronto
   para teste** já estão adicionadas.

   - `instagram_basic`
   - `instagram_manage_messages`
   - `instagram_manage_comments`
   - `instagram_manage_engagement`

A `public_profile` sempre aparece e não pode ser removida. É normal.

### 4.5 Registrar o endereço de retorno

De volta à **Configuração da API com login unificado**, registre este URL de
redirecionamento e salve. Use o seu endereço, sem barra no final:

```text
https://app.example.com/api/auth/callback
```

### 4.6 Criar a configuração de login

Não use o botão de **criar configuração** da página do login unificado: ele pede
permissões de anúncios e deixa de fora a `instagram_manage_engagement`. Crie a
configuração à mão.

No menu lateral, em **Login do Facebook para Empresas**, há dois itens parecidos,
que em português podem ter o mesmo nome. Um (*Settings*) tem os botões de OAuth. O
outro (*Configurations*) tem o botão **Criar configuração**: abra esse e escolha:

| Tela | Escolha |
|---|---|
| Nome | `DMChat` |
| Variação de login | **Geral** |
| Produtos | nenhum |
| Token de acesso | **Token de acesso do usuário do sistema** |
| Expiração do token | **Nunca** |
| Ativos | só **Contas do Instagram** |
| Permissões | só as quatro do passo 4.4 |

O tipo do token e a expiração não podem ser mudados depois. Com um token que
expira, o DMChat para de responder quando o prazo acaba.

No fim, copie o **ID da configuração**.

### 4.7 Convidar a conta do Instagram como testadora

1. Abra **Funções do app → Funções → Adicionar pessoas** e escolha **Testador do
   Instagram**, que é diferente de Testador. Informe o nome de usuário do Instagram.
2. No navegador, dentro do Instagram com essa conta, abra **Configurações →
   Permissões do site → Apps e sites → Convites de teste** e aceite.

Enquanto o convite não for aceito, essa conta não pode ser conectada.

### 4.8 Copiar os valores para o servidor

O ID e a chave secreta do app ficam em **Configurações do app → Básico**. No
servidor, abra `nano /opt/dmchat/.env` e preencha:

| Configuração | Valor |
|---|---|
| `META_APP_ID` | o ID do app |
| `META_APP_SECRET` | a chave secreta do app |
| `META_LOGIN_CONFIG_ID` | o ID da configuração do passo 4.6 |

Depois rode `grep -E '=$' .env` nessa pasta de novo. Não deve aparecer nada.

## 5. Ligar o DMChat

```sh
cd /opt/dmchat
docker compose up -d --wait
docker compose ps
```

Na primeira vez, as imagens são baixadas. `api`, `worker`, `postgres` e `proxy`
precisam estar rodando. O `migrate` prepara o banco e termina, por isso não aparece.

Agora confira o endereço, trocando o exemplo pelo seu:

```sh
curl -fsS https://app.example.com/healthz
```

A resposta precisa ser `ok`. O certificado HTTPS é emitido na primeira vez e pode
levar um minuto. Se continuar falhando depois disso, veja
[O endereço não abre](#o-endereço-não-abre).

Guarde uma cópia do `.env` em um gerenciador de senhas. Sem a
`TOKEN_ENCRYPTION_KEY`, todas as contas do Instagram precisam entrar de novo.

## 6. Conectar o webhook

É por ele que o Instagram avisa o DMChat sobre um comentário. O DMChat precisa
estar ligado, porque a Meta confere o endereço na hora de salvar.

1. No servidor, mostre o token de verificação:

   ```sh
   grep WEBHOOK_VERIFY_TOKEN /opt/dmchat/.env
   ```

2. No app da Meta, abra **Configuração da API com login unificado → Configurar
   webhooks** e informe:

   | Campo | Valor |
   |---|---|
   | URL de callback | `https://app.example.com/webhooks/instagram`, com o seu endereço |
   | Verificar token | o que vem depois do `=` |

3. Verifique e salve. Depois assine estes cinco campos:

   - `comments`
   - `messages`
   - `messaging_postbacks`
   - `messaging_referral`
   - `messaging_seen`

Pule **Gerar tokens de acesso** e **Conclua a análise do app**. O DMChat consegue o
próprio token quando você entra.

## 7. Entrar

1. Abra o seu endereço e digite a chave de acesso: o que vem depois de
   `ACCESS_KEY=` no `.env`. O navegador lembra dela por 30 dias.
2. Clique em **Continuar com a Meta** e escolha o portfólio empresarial do passo 4.2.
3. **Confira qual conta do Instagram está marcada.** A Meta pode deixar marcada
   outra conta sua. Deixe só as que o DMChat deve atender.
4. Se a Meta mostrar **Permitir acesso às mensagens**, ligue.
5. Aceite as permissões.

Você cai na lista de automações, com a sua conta no seletor de contas.

Para adicionar outra conta do Instagram depois, repita com ela o passo 2, o segundo
item do 4.2 e o 4.7. Em seguida, entre de novo **com todas as contas marcadas**. As
que ficarem de fora são desconectadas.

## 8. Criar e testar uma automação

1. Clique em **Nova automação**. Escolha um post, ou **Qualquer post**, e digite uma
   palavra-chave.
2. Escreva as mensagens e coloque o seu link.
3. Clique em **Publicar**. Um rascunho salvo não responde ninguém.
4. De **outra** conta do Instagram, comente a palavra-chave no post. O DMChat ignora
   comentários da própria conta.

Em segundos o comentário recebe a resposta, e a mensagem direta chega. Se o contato
não segue você, ela vai para as **solicitações de mensagens** dele. Se você ligou a
mensagem de boas-vindas, toque no botão e confira se o link vem.

Peça também a alguém sem função no app da Meta para testar. Quem comenta não precisa
ser testador.

Cada passo aparece em **Atividade**, com o motivo quando uma mensagem não foi
enviada.

Pronto: o DMChat está funcionando. Para atualizar, fazer backup ou mudar uma
configuração, veja [Self-hosting](self-hosting.md) (em inglês).

## Problemas comuns

### O comentário é respondido, mas a mensagem direta falha

A **Atividade** mostra “O Instagram não permitiu esta mensagem (Erro do Instagram
200)”.

O **Permitir acesso às mensagens** está desligado na conta do Instagram que
responde. Ligue como no [passo 2](#2-preparar-a-conta-do-instagram), em cada conta.
Não é preciso entrar de novo. Depois faça um comentário **novo**: o DMChat não
reenvia uma mensagem que falhou.

Se já estiver ligado, abra a configuração de login (4.6) e confira se a
`instagram_manage_messages` está na lista. Se precisar adicioná-la, entre de novo no
DMChat.

### Nada acontece depois do comentário

- A **Atividade** está vazia: confira se os cinco campos do webhook estão assinados
  (passo 6), se a conta é pública e se a automação está publicada.
- A automação vale para um post específico, e o comentário foi em outro.
- A palavra-chave está dentro de uma palavra maior. Só vale a palavra inteira.
- O comentário é uma resposta a outro comentário. Ligue **Incluir respostas a
  comentários** se quiser atender esses também.

### O endereço não abre

Veja o que o proxy diz:

```sh
cd /opt/dmchat
docker compose logs proxy --tail=50
```

- Confira se `dig +short app.example.com` mostra o IP do servidor e se as portas 80
  e 443 estão abertas.
- Se o registro mostrar que não foi possível obter um certificado e o endereço
  estiver certo, reinicie o proxy **uma vez** com `docker compose restart proxy` e
  espere um minuto. Não repita muitas vezes: as autoridades certificadoras limitam
  quantos certificados um endereço pode receber por semana.

### A Meta não mostra a “Configuração da API com login unificado”

O app não pertence a um portfólio empresarial. Conecte-o ao do passo 4.2.

### A conta do Instagram não aparece na hora de entrar

- Ela não está no portfólio escolhido. Adicione como no passo 4.2.
- É uma conta pessoal. Mude para profissional.
- O convite de testador não foi aceito (4.7).

### Não consigo entrar

- **URL bloqueado:** o URL de redirecionamento do passo 4.5 não é exatamente o seu
  endereço seguido de `/api/auth/callback`.
- O ID da configuração no `.env` não é o do passo 4.6. Depois de editar o `.env`,
  rode `docker compose up -d --wait` de novo.

### O webhook não é verificado

- O DMChat não está ligado, ou o `/healthz` não responde `ok`.
- O token foi colado com um espaço, ou não é o que está no `.env`.

Ainda travou? [Abra uma issue](https://github.com/mateusfonsek/open-dmchat/issues),
em português mesmo, com o passo e a mensagem que aparece. Antes, tire senhas, tokens
e dados pessoais.
