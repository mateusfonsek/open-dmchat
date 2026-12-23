import type { Language } from "./i18n";

/**
 * Readable text for every reason the backend stores: why a run was cancelled
 * (`run.cancel_reason`), why a comment was held back
 * (`comment_event.hold_reason`), why a tap was held back
 * (`message_event.hold_reason`), why a run failed (`run.error`, e.g. a follow
 * status lookup) and why a message was not sent
 * (`outbound_message.error_reason`). Keys are the stored values exactly.
 *
 * Adding a reason means adding one entry here; a reason missing from this
 * table is shown as stored, so a newer backend never breaks the Activity.
 */
export const REASONS: Record<string, Record<Language, string>> = {
	// Run cancel reasons.
	superseded: {
		en: "A newer run started for this contact",
		"pt-BR": "Uma execução mais recente começou para este contato",
	},
	human_reply: {
		en: "You replied to this contact yourself",
		"pt-BR": "Você respondeu este contato pessoalmente",
	},
	max_steps_per_run: {
		en: "Stopped by the loop guard: too many steps in one run",
		"pt-BR":
			"Interrompida pela proteção contra loops: passos demais em uma execução",
	},
	automation_deactivated: {
		en: "The automation was deactivated",
		"pt-BR": "A automação foi desativada",
	},
	automation_deleted: {
		en: "The automation was deleted",
		"pt-BR": "A automação foi excluída",
	},
	// Comment hold reasons: worded as history, the contact may have changed since.
	paused: {
		en: "The contact was paused",
		"pt-BR": "O contato estava pausado",
	},
	max_runs_per_hour: {
		en: "Too many runs for this contact in the last hour",
		"pt-BR": "Execuções demais para este contato na última hora",
	},
	// Tap hold reasons (also `paused` and `max_runs_per_hour`).
	inactive_automation: {
		en: "The button’s automation is no longer active",
		"pt-BR": "A automação do botão não está mais ativa",
	},
	invalid_payload: {
		en: "The button tapped is not valid",
		"pt-BR": "O botão tocado não é válido",
	},
	// Follow status lookup failures (also the send failure reasons below).
	"could not reach Instagram": {
		en: "Instagram couldn’t be reached after several attempts",
		"pt-BR": "Não foi possível acessar o Instagram após várias tentativas",
	},
	"Instagram access lost: sign in again": {
		en: "Instagram refused DMChat’s access; sign in again",
		"pt-BR": "O Instagram recusou o acesso do DMChat; entre novamente",
	},
	"stored flow version is not a valid flow": {
		en: "The automation’s saved flow couldn’t be read",
		"pt-BR": "Não foi possível ler o fluxo salvo da automação",
	},
	// Send failure reasons.
	"private reply already used": {
		en: "This comment already got its private reply",
		"pt-BR": "Este comentário já recebeu sua resposta privada",
	},
	"contact blocked the account": {
		en: "The contact blocked the account",
		"pt-BR": "O contato bloqueou a conta",
	},
	"contact unavailable": {
		en: "The contact can’t receive messages",
		"pt-BR": "O contato não pode receber mensagens",
	},
	"messaging window closed": {
		en: "The messaging window is closed",
		"pt-BR": "A janela de mensagens está fechada",
	},
	"rejected by Instagram": {
		en: "Instagram rejected the message",
		"pt-BR": "O Instagram recusou a mensagem",
	},
	"not permitted by Instagram": {
		en: "Instagram didn’t allow this message",
		"pt-BR": "O Instagram não permitiu esta mensagem",
	},
	"could not connect to Instagram": {
		en: "Instagram couldn’t be reached after several attempts",
		"pt-BR": "Não foi possível acessar o Instagram após várias tentativas",
	},
	"could not prepare the send": {
		en: "The message couldn’t be prepared for sending",
		"pt-BR": "Não foi possível preparar a mensagem para envio",
	},
	"outbound message has no valid content": {
		en: "The message content is not valid",
		"pt-BR": "O conteúdo da mensagem não é válido",
	},
	"contact has no identity on this channel account": {
		en: "The contact is not known on this Instagram account",
		"pt-BR": "O contato não é conhecido nesta conta do Instagram",
	},
	"outbound message kind cannot be sent yet": {
		en: "This kind of message can’t be sent yet",
		"pt-BR": "Este tipo de mensagem ainda não pode ser enviado",
	},
	"Instagram rejected access again after sign-in": {
		en: "Instagram refused access again after you signed in; sign in again",
		"pt-BR":
			"O Instagram recusou o acesso de novo depois que você entrou; entre novamente",
	},
	"Account has no channel account": {
		en: "The Account has no connected Instagram account",
		"pt-BR": "A Conta não tem uma conta do Instagram conectada",
	},
	"cannot decrypt the Business connection token": {
		en: "DMChat couldn’t read the stored Instagram access; sign in again",
		"pt-BR":
			"O DMChat não conseguiu ler o acesso ao Instagram salvo; entre novamente",
	},
	"Instagram temporarily unavailable": {
		en: "Instagram was unavailable after several attempts",
		"pt-BR": "O Instagram ficou indisponível após várias tentativas",
	},
	"Instagram rate limit reached": {
		en: "Instagram’s sending limit was reached after several attempts",
		"pt-BR":
			"O limite de envio do Instagram foi atingido após várias tentativas",
	},
	"delivery unknown after interrupted send": {
		en: "The send was interrupted after it started; Instagram may have delivered it",
		"pt-BR":
			"O envio foi interrompido depois de começar; o Instagram pode tê-la entregue",
	},
	"delivery unknown after transport error": {
		en: "Instagram’s answer was lost; it may have delivered the message",
		"pt-BR":
			"A resposta do Instagram se perdeu; ele pode ter entregue a mensagem",
	},
	"channel account changed": {
		en: "The Account is now connected to another Instagram account",
		"pt-BR": "A Conta agora está conectada a outra conta do Instagram",
	},
	"account disconnected": {
		en: "The Account was disconnected",
		"pt-BR": "A Conta foi desconectada",
	},
};

/** Readable text for a stored reason; unknown reasons are shown as stored. */
export function reasonText(reason: string, language: Language): string {
	return Object.hasOwn(REASONS, reason) ? REASONS[reason][language] : reason;
}
