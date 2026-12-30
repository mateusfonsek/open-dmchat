import type { Account } from "../generated/Account";
import type { Automation } from "../generated/Automation";
import type { HeldEvent } from "../generated/HeldEvent";
import type { MediaItem } from "../generated/MediaItem";
import type { RunDetail } from "../generated/RunDetail";
import type { Language } from "../i18n";
import type { LinkAnswers } from "../quickAutomation";

/** Everything here is made up. Pictures are renders kept beside this file. */
const pictures = import.meta.glob<string>("./posts/*.webp", {
	eager: true,
	import: "default",
});
const picture = (name: string) => pictures[`./posts/${name}.webp`] ?? null;

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const ago = (ms: number) => new Date(Date.now() - ms).toISOString();

const POSTS: [name: string, en: string, pt: string][] = [
	[
		"mountains",
		"7 days in the mountains. Comment GUIDE and I’ll send you the route.",
		"7 dias na montanha. Comente GUIA e eu te mando o roteiro.",
	],
	[
		"bread",
		"The bread that works on the first try. Comment RECIPE.",
		"O pão que dá certo de primeira. Comente RECEITA.",
	],
	[
		"calendar",
		"January bookings are open. Comment DATES.",
		"Agenda de janeiro aberta. Comente AGENDA.",
	],
	[
		"coffee",
		"My morning coffee, step by step. Comment COFFEE.",
		"Meu café da manhã, passo a passo. Comente CAFÉ.",
	],
	["plant", "Three plants that forgive you", "Três plantas que perdoam você"],
	["gift", "Giveaway: the winner is…", "Sorteio: quem ganhou foi…"],
];

export function media(language: Language): MediaItem[] {
	return POSTS.map(([name, en, pt], index) => ({
		id: name,
		caption: language === "en" ? en : pt,
		media_type: "IMAGE",
		media_product_type: "FEED",
		thumbnail_url: null,
		media_url: picture(name),
		permalink: null,
		timestamp: ago((index * 3 + 1) * DAY),
	}));
}

export const accounts: Account[] = [
	{
		id: "studio",
		username: "sample.studio",
		picture: picture("avatar"),
		disconnected: false,
	},
	{
		id: "bakery",
		username: "sample.bakery",
		picture: null,
		disconnected: false,
	},
];

function form(
	language: Language,
	keywords: [en: string[], pt: string[]],
	post: string | null,
	link: [en: string, pt: string, button: string, botao: string],
): LinkAnswers {
	const en = language === "en";
	return {
		post_scope: post ? "specific" : "any",
		media_id: post,
		keywords: keywords[en ? 0 : 1],
		exclude_keywords: [],
		include_replies: false,
		public_reply_variants: en
			? ["Just sent it to you!", "Check your DMs", "It’s in your inbox"]
			: ["Acabei de te mandar!", "Olha a sua DM", "Está no seu direct"],
		welcome_text: en
			? "Hi! Glad you liked it. Tap the button and it’s yours."
			: "Oi! Que bom que você gostou. Toque no botão e é seu.",
		welcome_button_title: en ? "Send it to me" : "Quero receber",
		follow_text: en
			? "Before I send it, would you follow the account? There’s a new one every week."
			: "Antes de mandar, você segue a conta? Toda semana sai um novo.",
		follow_button_title: en ? "I’m following" : "Já estou seguindo",
		link_text: link[en ? 0 : 1],
		link_buttons: [
			{ title: link[en ? 2 : 3], url: "https://example.com/guide" },
		],
	};
}

export function automations(language: Language): Automation[] {
	const en = language === "en";
	const base = {
		template_id: "comment-to-dm-link",
		template_version: 1,
		draft_saved: true,
		revision: 1,
	};
	const all = {
		like_comment: true,
		public_reply: true,
		welcome_message: true,
		ask_to_follow: true,
	};
	return [
		{
			...base,
			id: "guide",
			name: en ? "Mountain guide" : "Guia da montanha",
			status: "active",
			toggles: all,
			answers: form(
				language,
				[
					["guide", "route"],
					["guia", "roteiro"],
				],
				"mountains",
				[
					"Here’s the full route, with maps and costs for each day.",
					"Aqui está o roteiro completo, com mapas e custos de cada dia.",
					"Open the guide",
					"Abrir o guia",
				],
			),
			live_version: 2,
			has_unpublished_changes: false,
			live_post_scope: "specific",
			live_media_id: "mountains",
			created_at: ago(DAY),
		},
		{
			...base,
			id: "recipe",
			name: en ? "Bread recipe" : "Receita do pão",
			status: "active",
			toggles: { ...all, ask_to_follow: false },
			answers: form(language, [["recipe"], ["receita"]], "bread", [
				"The recipe is yours. Good baking!",
				"A receita é sua. Bom pão!",
				"See the recipe",
				"Ver a receita",
			]),
			live_version: 1,
			has_unpublished_changes: true,
			live_post_scope: "specific",
			live_media_id: "bread",
			created_at: ago(4 * DAY),
		},
		{
			...base,
			id: "dates",
			name: en ? "January bookings" : "Agenda de janeiro",
			status: "draft",
			toggles: { ...all, ask_to_follow: false, welcome_message: false },
			answers: form(language, [["dates"], ["agenda"]], "calendar", [
				"These are the days still free. Pick yours.",
				"Estes são os dias livres. Escolha o seu.",
				"Book a time",
				"Marcar horário",
			]),
			live_version: null,
			has_unpublished_changes: true,
			live_post_scope: null,
			live_media_id: null,
			created_at: ago(7 * DAY),
		},
		{
			...base,
			id: "price",
			name: en ? "Price list" : "Tabela de preços",
			status: "inactive",
			toggles: { ...all, public_reply: false },
			answers: form(
				language,
				[
					["price", "how much"],
					["preço", "quanto custa"],
				],
				null,
				[
					"Here’s the price list. Any questions, just write back.",
					"Aqui está a tabela de preços. Qualquer dúvida, é só responder.",
					"See prices",
					"Ver preços",
				],
			),
			live_version: 3,
			has_unpublished_changes: false,
			live_post_scope: "any",
			live_media_id: null,
			created_at: ago(20 * DAY),
		},
	];
}

/** The runs of one automation, following the texts of its own form. */
export function runs(automation: Automation): RunDetail[] {
	if (automation.live_version === null) return [];
	const answers = automation.answers as LinkAnswers;
	const contacts: [string, RunDetail["outcome"], number][] = [
		["ana.example", "completed", 4 * MINUTE],
		["leo.example", "waiting", 26 * MINUTE],
		["mia.example", "completed", 51 * MINUTE],
		["caio.example", "failed", 2 * HOUR],
		["nina.example", "completed", 3 * HOUR],
		["theo.example", "cancelled", 5 * HOUR],
		["bia.example", "completed", 9 * HOUR],
	];
	return contacts.map(([username, outcome, age], index) => {
		const at = (seconds: number) => ago(age - seconds * 1000);
		const steps: RunDetail["steps"] = [];
		const messages: RunDetail["messages"] = [];
		const add = (
			type: string,
			kind: string | null,
			text: string | null,
			seconds: number,
			failed = false,
		) => {
			const node = `${type}-${steps.length}`;
			steps.push({ node_id: node, node_type: type, executed_at: at(seconds) });
			if (kind)
				messages.push({
					id: `${automation.id}-${index}-${node}`,
					node_id: node,
					kind,
					status: failed ? "failed" : "sent",
					text,
					error_reason: failed ? "private reply already used" : null,
					error_code: failed ? -1 : null,
					error_subcode: failed ? 2534023 : null,
					queued_at: at(seconds),
					sent_at: failed ? null : at(seconds + 1),
				});
		};
		add("like_comment", "like", null, 1);
		if (automation.toggles.public_reply)
			add(
				"public_reply",
				"public_reply",
				answers.public_reply_variants?.[index % 3] ?? "",
				2,
			);
		add(
			"send_message",
			"private_reply",
			answers.welcome_text ?? "",
			3,
			outcome === "failed",
		);
		if (outcome === "completed") {
			if (automation.toggles.ask_to_follow) add("condition", null, null, 18);
			add("send_message", "message", answers.link_text, 19);
		}
		return {
			id: `run-${index}`,
			outcome,
			started_by: "comment",
			cancel_reason: outcome === "cancelled" ? "human_reply" : null,
			error: null,
			username,
			flow_version: automation.live_version ?? 1,
			comment_text: answers.keywords[index % answers.keywords.length],
			started_at: at(0),
			ended_at: outcome === "waiting" ? null : at(20),
			steps,
			messages,
		};
	});
}

export function heldEvents(language: Language): HeldEvent[] {
	const en = language === "en";
	const event = (
		id: string,
		username: string,
		text: string | null,
		reason: string,
		age: number,
		pause: number | null,
	): HeldEvent => ({
		id,
		kind: text ? "comment" : "tap",
		contact_id: username,
		username,
		text,
		reason,
		received_at: ago(age),
		paused_until: pause ? ago(-pause) : null,
	});
	return [
		event(
			"h1",
			"theo.example",
			en ? "guide please!" : "quero o guia!",
			"paused",
			38 * MINUTE,
			19 * HOUR,
		),
		event(
			"h2",
			"lara.example",
			en ? "recipe" : "receita",
			"paused",
			3 * HOUR,
			14 * HOUR,
		),
		event("h3", "hugo.example", null, "max_runs_per_hour", 26 * HOUR, null),
		event(
			"h4",
			"iris.example",
			en ? "how much is it?" : "quanto custa?",
			"paused",
			3 * DAY,
			null,
		),
	];
}
