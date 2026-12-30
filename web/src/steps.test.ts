import { expect, it } from "vitest";
import answers from "../../crates/test-support/tests/fixtures/link-answers.json";
import { type LinkAnswers, validate } from "./quickAutomation";
import { remainingErrors, STEPS, stepOf, stepState } from "./steps";

const form = answers as LinkAnswers;
const state = (
	step: (typeof STEPS)[number],
	toggles: Record<string, boolean>,
	patch: Partial<LinkAnswers> = {},
) => stepState(step, { ...form, ...patch }, toggles, []);

it("puts every answer of the form in its step", () => {
	expect(Object.keys(form).map((field) => [field, stepOf(field)])).toEqual([
		["post_scope", "trigger"],
		["media_id", "trigger"],
		["keywords", "trigger"],
		["exclude_keywords", "trigger"],
		["include_replies", "trigger"],
		["public_reply_variants", "public"],
		["welcome_text", "welcome"],
		["welcome_button_title", "welcome"],
		["follow_text", "follow"],
		["follow_button_title", "follow"],
		["link_text", "link"],
		["link_buttons", "link"],
	]);
});

it("tells steps apart that are off, unavailable, incomplete and complete", () => {
	expect(STEPS.map((step) => state(step, {}))).toEqual([
		"done",
		"off",
		"off",
		"locked",
		"done",
	]);
	expect(state("follow", { welcome_message: true })).toBe("off");
	expect(state("public", { like_comment: true })).toBe("done");
	expect(state("trigger", {}, { keywords: [] })).toBe("todo");
	const errors = validate({ ...form, keywords: [] });
	expect(stepState("trigger", form, {}, errors)).toBe("error");
});

it("keeps reported errors until their field is fixed", () => {
	const broken = { ...form, keywords: [], link_text: "" };
	const errors = validate(broken);
	expect(errors).toHaveLength(2);
	const fixed = { ...broken, keywords: ["guide"] };
	expect(remainingErrors(errors, ["keywords"], fixed, {})).toEqual([errors[1]]);
	expect(remainingErrors(errors, ["keywords"], broken, {})).toEqual(errors);
	// New problems are not reported while typing.
	expect(remainingErrors([], ["keywords"], broken, {})).toEqual([]);
});
