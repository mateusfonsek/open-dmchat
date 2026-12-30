import { expect, it } from "vitest";
import { messages } from "./i18n";
import {
	describe as describeError,
	isHttpsUrl,
	isLocked,
	type LinkAnswers,
	parseKeywords,
	setToggle,
	validate,
} from "./quickAutomation";

const valid: LinkAnswers = {
	post_scope: "specific",
	media_id: "8000000000000001",
	keywords: ["link"],
	link_text: "Here it is",
	link_buttons: [{ title: "Open", url: "https://example.com" }],
};

const codes = (answers: Partial<LinkAnswers>) =>
	validate({ ...valid, ...answers }).map(
		(e) =>
			`${e.field}${e.index === null ? "" : `[${e.index}].${e.part}`}:${e.code}${e.limit === null ? "" : `/${e.limit}${e.unit ?? ""}`}`,
	);

it("counts public reply characters per variant and localizes the limit", () => {
	const answers = {
		...valid,
		public_reply_variants: ["📩".repeat(2200), "📩".repeat(2201)],
	};
	expect(validate(answers)).toEqual([]);
	const errors = validate(answers, { public_reply: true });
	expect(errors).toHaveLength(1);
	expect(errors[0]).toMatchObject({
		field: "public_reply_variants",
		index: 1,
		code: "too_long",
		limit: 2200,
		unit: "chars",
	});
	expect(describeError(errors[0], messages.en.errors)).toContain(
		"2200 characters",
	);
	expect(describeError(errors[0], messages["pt-BR"].errors)).toContain(
		"2200 caracteres",
	);
});

it("accepts a complete form", () => {
	expect(validate(valid)).toEqual([]);
	expect(codes({ post_scope: "any", media_id: null })).toEqual([]);
});

it("requires a post for the specific scope and at least one keyword", () => {
	expect(codes({ media_id: null, keywords: [] })).toEqual([
		"media_id:required",
		"keywords:required",
	]);
	expect(codes({ keywords: ["!!"] })).toEqual(["keywords[0].null:invalid"]);
	expect(codes({ keywords: ["🔥"] })).toEqual([]);
});

it("caps both keyword lists, reporting each once", () => {
	const words = (n: number) => Array.from({ length: n }, (_, i) => `word${i}`);
	expect(codes({ keywords: words(100) })).toEqual([]);
	expect(codes({ keywords: words(101), exclude_keywords: ["word1"] })).toEqual([
		"keywords:too_many/100",
	]);
	expect(codes({ keywords: words(101), exclude_keywords: words(101) })).toEqual(
		["keywords:too_many/100", "exclude_keywords:too_many/100"],
	);
});

it("limits text to 640 characters with buttons and 1000 bytes without", () => {
	expect(codes({ link_text: "é".repeat(640) })).toEqual([]);
	expect(codes({ link_text: "a".repeat(641) })).toEqual([
		"link_text:too_long/640chars",
	]);
	// Without buttons the limit is in bytes: 'é' takes two.
	expect(codes({ link_text: "é".repeat(500), link_buttons: [] })).toEqual([
		"link_buttons:too_few/1",
	]);
	expect(codes({ link_text: "é".repeat(501), link_buttons: [] })).toEqual([
		"link_text:too_long/1000bytes",
		"link_buttons:too_few/1",
	]);
	expect(codes({ link_text: "  " })).toEqual(["link_text:required"]);
});

it("allows one to three buttons with short titles and https links", () => {
	const button = valid.link_buttons[0];
	expect(
		codes({
			link_buttons: [
				{ title: "x".repeat(21), url: "http://example.com" },
				{ title: "", url: "" },
				button,
				button,
			],
		}),
	).toEqual([
		"link_buttons:too_many/3",
		"link_buttons[0].title:too_long/20chars",
		"link_buttons[0].url:invalid_url",
		"link_buttons[1].title:required",
		"link_buttons[1].url:required",
	]);
});

it("recognises https links only", () => {
	expect(isHttpsUrl("https://example.com/a?b=1")).toBe(true);
	for (const bad of [
		"http://example.com",
		"example.com",
		" https://example.com",
		"https://",
	])
		expect(isHttpsUrl(bad)).toBe(false);
});

it("splits keywords on commas", () => {
	expect(parseKeywords(" link, guia , ,🔥")).toEqual(["link", "guia", "🔥"]);
});

it("explains every error in English and Brazilian Portuguese", () => {
	const [tooLong] = validate({ ...valid, link_text: "a".repeat(641) });
	expect(describeError(tooLong, messages.en.errors)).toBe(
		"Too long: at most 640 characters.",
	);
	expect(describeError(tooLong, messages["pt-BR"].errors)).toBe(
		"Muito longo: no máximo 640 caracteres.",
	);
	expect(Object.keys(messages["pt-BR"]).sort()).toEqual(
		Object.keys(messages.en).sort(),
	);
	expect(Object.keys(messages["pt-BR"].errors).sort()).toEqual(
		Object.keys(messages.en.errors).sort(),
	);
});

it("checks welcome fields only when enabled and counts Unicode characters", () => {
	const answers = {
		...valid,
		welcome_text: "📩".repeat(640),
		welcome_button_title: "📩".repeat(20),
	};
	const toggles = { welcome_message: true };
	expect(validate(answers, toggles)).toEqual([]);
	const long = {
		...answers,
		welcome_text: `${answers.welcome_text}!`,
		welcome_button_title: `${answers.welcome_button_title}!`,
	};
	expect(validate(long)).toEqual([]);
	expect(validate(long, toggles)).toMatchObject([
		{ field: "welcome_text", limit: 640 },
		{ field: "welcome_button_title", limit: 20 },
	]);
	expect(validate(valid, toggles).map((e) => e.code)).toEqual([
		"required",
		"required",
	]);
});

it("locks ask to follow until the welcome message is on", () => {
	expect(isLocked({}, "ask_to_follow")).toBe(true);
	expect(isLocked({ welcome_message: false }, "ask_to_follow")).toBe(true);
	expect(isLocked({ welcome_message: true }, "ask_to_follow")).toBe(false);
	expect(isLocked({}, "welcome_message")).toBe(false);
	// A locked toggle cannot be turned on.
	expect(setToggle({}, "ask_to_follow", true)).toEqual({});
	const on = setToggle(
		setToggle({}, "welcome_message", true),
		"ask_to_follow",
		true,
	);
	expect(on).toEqual({ welcome_message: true, ask_to_follow: true });
	// Turning the welcome message off turns the follow gate off too.
	expect(setToggle(on, "welcome_message", false)).toEqual({
		welcome_message: false,
		ask_to_follow: false,
	});
});

it("validates the follow request only while ask to follow is on", () => {
	const answers = {
		...valid,
		welcome_text: "Hi",
		welcome_button_title: "Send it",
		follow_text: "",
		follow_button_title: "x".repeat(21),
	};
	expect(validate(answers, { welcome_message: true })).toEqual([]);
	const fields = (toggles: Record<string, boolean>) =>
		validate(answers, toggles).map((e) => `${e.field}:${e.code}`);
	expect(fields({ welcome_message: true, ask_to_follow: true })).toEqual([
		"follow_text:required",
		"follow_button_title:too_long",
	]);
	expect(
		fields({ ask_to_follow: true }).filter((f) => f.startsWith("ask")),
	).toEqual(["ask_to_follow:requires"]);
});

it("rejects malformed links before URL parsing repairs them", () => {
	for (const url of [
		"https:example.com",
		"https:///example.com",
		"https://example.com/a b",
		"https://exa\nmple.com",
		"https:\\example.com",
		"javascript:alert(1)",
	])
		expect(isHttpsUrl(url)).toBe(false);
	expect(isHttpsUrl("HTTPS://café.example.com/a%20b")).toBe(true);
});

it("validates each keyword and compares exclusions by the matching rules", () => {
	for (const [positive, excluded] of [
		["link", "LÍNK!"],
		["send link", "Send,\nlink"],
		["❤️", "❤"],
		["quero link", "link"],
		["eu QUÉRO,\nlink agora", "quero link"],
		["❤️🔥", "🔥"],
		["link‼️", "‼"],
	]) {
		expect(
			validate({
				...valid,
				keywords: [positive],
				exclude_keywords: ["no", excluded],
			}),
		).toMatchObject([
			{ field: "exclude_keywords", index: 1, code: "keyword_conflict" },
		]);
	}
	expect(
		validate({ ...valid, keywords: ["x", "!!"], exclude_keywords: ["\u200b"] }),
	).toMatchObject([
		{ field: "keywords", index: 1, code: "invalid" },
		{ field: "exclude_keywords", index: 0, code: "invalid" },
	]);
});

it("accepts emoji punctuation and keycaps in both keyword lists", () => {
	for (const emoji of ["‼️", "⁉️", "〰️", "〽️", "#️⃣", "*️⃣", "1️⃣", "🏳️‍🌈", "🇧🇷"]) {
		expect(codes({ keywords: [emoji] }), emoji).toEqual([]);
		expect(codes({ exclude_keywords: [emoji] }), emoji).toEqual([]);
	}
});

it("allows exclusions that only match longer words or nonadjacent phrases", () => {
	expect(
		codes({
			keywords: ["linkedin", "send me link"],
			exclude_keywords: ["send link", "no link", "linked"],
		}),
	).toEqual([]);
	// Letter emoji are part of a word, as in the server's matcher.
	expect(codes({ keywords: ["🅰b"], exclude_keywords: ["b"] })).toEqual([]);
	expect(codes({ keywords: ["🅰️"], exclude_keywords: ["Ⓜ️"] })).toEqual([]);
});

it("explains spaces in a link in both languages", () => {
	const [error] = validate({
		...valid,
		link_buttons: [{ title: "Guide", url: "https://example.com/my file.pdf" }],
	});
	expect(describeError(error, messages.en.errors)).toContain("without spaces");
	expect(describeError(error, messages["pt-BR"].errors)).toContain(
		"sem espaços",
	);
});
