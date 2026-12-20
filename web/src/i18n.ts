export const messages = {
	en: {
		language: "Language",
		loading: "Loading…",
		title: "Sign in to DMChat",
		intro:
			"Turn Instagram comments into direct messages with your professional account.",
		requirement:
			"You’ll need a Meta business portfolio. You can create one during sign-in.",
		enter: "Continue with Meta",
		again: "Sign in again",
		out: "Sign out",
		choose: "Choose an Account",
		change: "Switch Account",
		empty: "No Instagram accounts shared",
		help: "Sign in again and share a professional Instagram account.",
		disconnected:
			"Account disconnected. Automations have stopped. Your data is saved.",
		automations: "Automations",
		none: "No automations yet",
		authError: "Sign-in didn’t finish. Please try again.",
		failed: "Couldn’t reach DMChat. Please try again.",
		retry: "Retry",
	},
	"pt-BR": {
		language: "Idioma",
		loading: "Carregando…",
		title: "Entrar no DMChat",
		intro:
			"Transforme comentários do Instagram em mensagens diretas com sua conta profissional.",
		requirement:
			"Você precisa de um portfólio empresarial da Meta. É possível criar um ao entrar.",
		enter: "Continuar com a Meta",
		again: "Entrar novamente",
		out: "Sair",
		choose: "Escolha uma Conta",
		change: "Trocar de Conta",
		empty: "Nenhuma conta do Instagram compartilhada",
		help: "Entre novamente e compartilhe uma conta profissional do Instagram.",
		disconnected:
			"Conta desconectada. As automações pararam. Seus dados estão salvos.",
		automations: "Automações",
		none: "Nenhuma automação ainda",
		authError: "Não foi possível concluir a entrada. Tente novamente.",
		failed: "Não foi possível acessar o DMChat. Tente novamente.",
		retry: "Tentar novamente",
	},
};
export type Language = keyof typeof messages;
export function initialLanguage(): Language {
	const saved = localStorage.getItem("language");
	if (saved === "en" || saved === "pt-BR") return saved;
	return navigator.language.toLowerCase().split("-")[0] === "pt"
		? "pt-BR"
		: "en";
}
