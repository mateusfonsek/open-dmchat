import type { FieldError } from "./generated/FieldError";

/** Instagram limits, mirrored from the `content` crate, and DMChat's own cap on
 * keywords, mirrored from the `core` crate. */
export const LIMITS = {
	textBytes: 1000,
	buttonTextChars: 640,
	buttons: 3,
	replyVariants: 3,
	publicReplyChars: 2200,
	buttonTitleChars: 20,
	keywords: 100,
} as const;

export type LinkButton = { title: string; url: string };

/** The answers of the comment-to-dm-link form this screen edits. */
export type LinkAnswers = {
	post_scope: "specific" | "any";
	media_id: string | null;
	keywords: string[];
	exclude_keywords?: string[];
	include_replies?: boolean;
	public_reply_variants?: string[];
	welcome_text?: string;
	welcome_button_title?: string;
	follow_text?: string;
	follow_button_title?: string;
	link_text: string;
	link_buttons: LinkButton[];
	[other: string]: unknown;
};

/**
 * Toggles that need other toggles on, mirrored from the template's
 * `requires`: the follow gate continues from the welcome message's button.
 */
export const TOGGLE_REQUIRES: Record<string, string[]> = {
	ask_to_follow: ["welcome_message"],
};

/** A toggle is locked (off and disabled) while a toggle it needs is off. */
export function isLocked(
	toggles: Record<string, boolean>,
	name: string,
): boolean {
	return (TOGGLE_REQUIRES[name] ?? []).some((required) => !toggles[required]);
}

/**
 * Turns a toggle on or off. Turning one off also turns off the toggles that
 * need it; a locked toggle cannot be turned on.
 */
export function setToggle(
	toggles: Record<string, boolean>,
	name: string,
	on: boolean,
): Record<string, boolean> {
	if (on && isLocked(toggles, name)) return toggles;
	let next = { ...toggles, [name]: on };
	if (!on)
		for (const [dependent, requires] of Object.entries(TOGGLE_REQUIRES))
			if (requires.includes(name) && next[dependent])
				next = setToggle(next, dependent, false);
	return next;
}

export function chars(text: string): number {
	return [...text].length;
}

export function bytes(text: string): number {
	return new TextEncoder().encode(text).length;
}

/** Keywords typed as one comma-separated line. */
export function parseKeywords(input: string): string[] {
	return input
		.split(",")
		.map((k) => k.trim())
		.filter((k) => k.length > 0);
}

export function isHttpsUrl(value: string): boolean {
	if (!/^https:\/\/[^/]/i.test(value) || /[\s\p{Cc}\\]/u.test(value))
		return false;
	try {
		const url = new URL(value);
		return url.protocol === "https:" && url.hostname.length > 0;
	} catch {
		return false;
	}
}

/** How long the link text may be, and in which unit, given its buttons. */
export function textLimit(answers: LinkAnswers): {
	used: number;
	limit: number;
	unit: "bytes" | "chars";
} {
	return answers.link_buttons.length > 0
		? {
				used: chars(answers.link_text),
				limit: LIMITS.buttonTextChars,
				unit: "chars",
			}
		: {
				used: bytes(answers.link_text),
				limit: LIMITS.textBytes,
				unit: "bytes",
			};
}

function error(
	field: string,
	code: FieldError["code"],
	extra: Partial<FieldError> = {},
): FieldError {
	return {
		field,
		code,
		index: null,
		part: null,
		limit: null,
		unit: null,
		...extra,
	};
}

/** Mirror Keyword::parse, including whole-word and emoji presentation rules. */
function parseKeyword(raw: string) {
	const normalized = [...raw.normalize("NFD").replace(/\p{M}/gu, "")]
		.map((c) => c.toLowerCase())
		.join("");
	const words = normalized.match(/[\p{Alphabetic}\p{N}]+/gu);
	if (words) return { words: ` ${words.join(" ")} ` };
	// Strip the presentation selector, whitespace and ASCII punctuation.
	const symbols = raw.replace(
		/\uFE0F|[\s\x21-\x2f\x3a-\x40\x5b-\x60\x7b-\x7e]/gu,
		"",
	);
	return /\p{S}|\p{Emoji}|\u20E3/u.test(symbols) ? { symbols } : undefined;
}

/**
 * Checks the form against Instagram's limits before it is sent. The server
 * applies the same rules and answers with errors of the same shape.
 */
export function validate(
	answers: LinkAnswers,
	toggles: Record<string, boolean> = {},
): FieldError[] {
	const errors: FieldError[] = [];
	if (answers.post_scope === "specific" && !answers.media_id?.trim())
		errors.push(error("media_id", "required"));
	if (!answers.keywords.length) errors.push(error("keywords", "required"));
	const oversized = (["keywords", "exclude_keywords"] as const).filter(
		(field) => (answers[field]?.length ?? 0) > LIMITS.keywords,
	);
	for (const field of oversized)
		errors.push(error(field, "too_many", { limit: LIMITS.keywords }));
	// Like the server, items are only checked once both lists fit.
	const keywords = oversized.length ? [] : answers.keywords;
	const excluded = oversized.length ? [] : answers.exclude_keywords;
	const phrases = new Set<string>();
	const texts = new Set<string>();
	keywords.forEach((raw, index) => {
		const key = parseKeyword(raw);
		if (!key) {
			errors.push(error("keywords", "invalid", { index }));
			return;
		}
		// Spaces delimit whole words. Symbol exclusions search the original
		// text, including emoji alongside words.
		if (key.words) phrases.add(key.words);
		texts.add(raw.replace(/\uFE0F/gu, ""));
	});
	const includedWords = [...phrases];
	const includedTexts = [...texts];
	excluded?.forEach((raw, index) => {
		const key = parseKeyword(raw);
		if (!key) {
			errors.push(error("exclude_keywords", "invalid", { index }));
			return;
		}
		const { words, symbols } = key;
		if (
			words !== undefined
				? includedWords.some((text) => text.includes(words))
				: includedTexts.some((text) => text.includes(symbols))
		)
			errors.push(error("exclude_keywords", "keyword_conflict", { index }));
	});
	if (toggles.public_reply) {
		const variants = answers.public_reply_variants ?? [];
		if (!variants.length)
			errors.push(error("public_reply_variants", "too_few", { limit: 1 }));
		if (variants.length > LIMITS.replyVariants)
			errors.push(
				error("public_reply_variants", "too_many", {
					limit: LIMITS.replyVariants,
				}),
			);
		variants.forEach((text, index) => {
			if (!text.trim())
				errors.push(error("public_reply_variants", "required", { index }));
			else if (chars(text) > LIMITS.publicReplyChars)
				errors.push(
					error("public_reply_variants", "too_long", {
						index,
						limit: LIMITS.publicReplyChars,
						unit: "chars",
					}),
				);
		});
	}
	for (const [name, requires] of Object.entries(TOGGLE_REQUIRES))
		if (toggles[name] && requires.some((r) => !toggles[r]))
			errors.push(error(name, "requires"));
	for (const [toggle, fields] of [
		[
			"welcome_message",
			[
				["welcome_text", LIMITS.buttonTextChars],
				["welcome_button_title", LIMITS.buttonTitleChars],
			],
		],
		[
			"ask_to_follow",
			[
				["follow_text", LIMITS.buttonTextChars],
				["follow_button_title", LIMITS.buttonTitleChars],
			],
		],
	] as const) {
		if (!toggles[toggle]) continue;
		for (const [field, limit] of fields) {
			const value = answers[field] ?? "";
			if (!value.trim()) errors.push(error(field, "required"));
			else if (chars(value) > limit)
				errors.push(error(field, "too_long", { limit, unit: "chars" }));
		}
	}
	const text = textLimit(answers);
	if (answers.link_text.trim() === "")
		errors.push(error("link_text", "required"));
	else if (text.used > text.limit)
		errors.push(
			error("link_text", "too_long", { limit: text.limit, unit: text.unit }),
		);
	if (answers.link_buttons.length < 1)
		errors.push(error("link_buttons", "too_few", { limit: 1 }));
	if (answers.link_buttons.length > LIMITS.buttons)
		errors.push(error("link_buttons", "too_many", { limit: LIMITS.buttons }));
	answers.link_buttons.forEach((button, index) => {
		if (button.title.trim() === "")
			errors.push(error("link_buttons", "required", { index, part: "title" }));
		else if (chars(button.title) > LIMITS.buttonTitleChars)
			errors.push(
				error("link_buttons", "too_long", {
					index,
					part: "title",
					limit: LIMITS.buttonTitleChars,
					unit: "chars",
				}),
			);
		if (button.url.trim() === "")
			errors.push(error("link_buttons", "required", { index, part: "url" }));
		else if (!isHttpsUrl(button.url))
			errors.push(error("link_buttons", "invalid_url", { index, part: "url" }));
	});
	return errors;
}

/** Errors about one field (and optionally one item and part of it). */
export function errorsFor(
	errors: FieldError[],
	field: string,
	index: number | null = null,
	part: FieldError["part"] = null,
): FieldError[] {
	return errors.filter(
		(e) => e.field === field && e.index === index && e.part === part,
	);
}

type ErrorTexts = Record<
	| "required"
	| "invalid"
	| "too_long_chars"
	| "too_long_bytes"
	| "too_few"
	| "too_many"
	| "invalid_url"
	| "keyword_conflict"
	| "requires",
	string
>;

/** A readable message for an error, in the given texts' language. */
export function describe(e: FieldError, texts: ErrorTexts): string {
	const key: keyof ErrorTexts =
		e.code === "too_long"
			? e.unit === "bytes"
				? "too_long_bytes"
				: "too_long_chars"
			: e.code === "unknown_toggle" || e.code === "unknown_answer"
				? "invalid"
				: e.code;
	return texts[key].replace("{limit}", String(e.limit ?? ""));
}
