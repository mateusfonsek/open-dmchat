import type { FieldError } from "./generated/FieldError";
import { type LinkAnswers, isLocked, validate } from "./quickAutomation";

/** The editor's steps, in the order a contact lives them. */
export const STEPS = [
	"trigger",
	"public",
	"welcome",
	"follow",
	"link",
] as const;
export type Step = (typeof STEPS)[number];

/** Every answer and toggle of the form belongs to one step. */
const FIELDS: Record<Step, string[]> = {
	trigger: [
		"post_scope",
		"media_id",
		"keywords",
		"exclude_keywords",
		"include_replies",
	],
	public: ["like_comment", "public_reply", "public_reply_variants"],
	welcome: ["welcome_message", "welcome_text", "welcome_button_title"],
	follow: ["ask_to_follow", "follow_text", "follow_button_title"],
	link: ["link_text", "link_buttons"],
};

export function stepOf(field: string): Step {
	return STEPS.find((step) => FIELDS[step].includes(field)) ?? "trigger";
}

/** Steps with errors, in order. */
export function stepsWith(errors: FieldError[]): Step[] {
	return STEPS.filter((step) => errors.some((e) => stepOf(e.field) === step));
}

export type StepState = "error" | "done" | "off" | "locked" | "todo";

/**
 * How a step stands: `error` only for errors the owner was already told
 * about, `todo` while something is still missing.
 */
export function stepState(
	step: Step,
	answers: LinkAnswers,
	toggles: Record<string, boolean>,
	errors: FieldError[],
): StepState {
	if (stepsWith(errors).includes(step)) return "error";
	if (step === "follow" && isLocked(toggles, "ask_to_follow")) return "locked";
	if (
		(step === "public" && !toggles.like_comment && !toggles.public_reply) ||
		(step === "welcome" && !toggles.welcome_message) ||
		(step === "follow" && !toggles.ask_to_follow)
	)
		return "off";
	return stepsWith(validate(answers, toggles)).includes(step) ? "todo" : "done";
}

/**
 * The reported errors that remain after an edit: the ones in fields it did
 * not touch, and in touched fields the ones that still apply.
 */
export function remainingErrors(
	errors: FieldError[],
	touched: string[],
	answers: LinkAnswers,
	toggles: Record<string, boolean>,
): FieldError[] {
	if (!errors.length) return errors;
	const found = validate(answers, toggles);
	return errors.filter(
		(e) =>
			!touched.includes(e.field) ||
			found.some(
				(f) =>
					f.field === e.field &&
					f.index === e.index &&
					f.part === e.part &&
					f.code === e.code,
			),
	);
}
