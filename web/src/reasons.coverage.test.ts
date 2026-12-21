// @vitest-environment node
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";
import { REASONS } from "./reasons";

/**
 * Every reason the backend can store in `run.cancel_reason`, `run.error`
 * (follow status lookups), `comment_event.hold_reason`,
 * `message_event.hold_reason` or `outbound_message.error_reason`, read from
 * the Rust sources where those reasons are written.
 */
function storedReasons(): Set<string> {
	const crates = fileURLToPath(new URL("../../crates/", import.meta.url));
	const files = readdirSync(crates, { recursive: true, encoding: "utf8" })
		.filter((f) => /\/src\/.*\.rs$/.test(f.replaceAll("\\", "/")))
		.map((f) => readFileSync(crates + f, "utf8"));
	const literals = (text: string) =>
		[...text.matchAll(/"([^"\\]+)"/g)].map((m) => m[1]);
	// The argument lists of calls (not definitions) that store a reason.
	const calls =
		/(?<!fn )\b(?:mark_failed|settle_send|cancel_active|withdraw_pending|cancel_runs|run::stop|hold_comment)\(([^;]*?)\)\s*\.await/g;
	const direct = [
		/\bPermanent\(\s*"([^"]+)"/g,
		/\bUnsendable::Fail\(\s*"([^"]+)"/g,
		/\blet reason = "([^"]+)"/g,
		/Rejection::\w+ => "([^"]+)"/g,
		/\) => Some\("([^"]+)"\)/g,
		/HoldReason::\w+ => "([^"]+)"/g,
		/\bAnswer::(?:Fail|Retry)\(\s*"([^"]+)"/g,
		/\bfail\("([^"]+)"\)/g,
		/\.record\(conn, "([^"]+)"\)/g,
		/\bTap::Held\(\s*"([^"]+)"/g,
		// Named reasons, e.g. AUTOMATION_DELETED or NO_CHANNEL_ACCOUNT.
		/const (?:AUTOMATION_\w+|DELIVERY_UNKNOWN_\w+|NO_CHANNEL_ACCOUNT|ACCESS_LOST|INVALID_PAYLOAD): &str =\s*"([^"]+)"/g,
	];
	const found = new Set<string>();
	for (const file of files) {
		for (const call of file.matchAll(calls))
			for (const literal of literals(call[1])) found.add(literal);
		for (const pattern of direct)
			for (const match of file.matchAll(pattern)) found.add(match[1]);
	}
	return found;
}

it("has an English and a Portuguese text for every reason the backend stores", () => {
	const reasons = storedReasons();
	// The scan must keep finding reasons of every kind.
	for (const known of [
		"superseded",
		"human_reply",
		"max_steps_per_run",
		"automation_deactivated",
		"automation_deleted",
		"paused",
		"max_runs_per_hour",
		"contact blocked the account",
		"Instagram rate limit reached",
		"Account has no channel account",
		"delivery unknown after transport error",
		"delivery unknown after interrupted send",
		"could not prepare the send",
		"could not reach Instagram",
		"Instagram access lost: sign in again",
		"inactive_automation",
		"invalid_payload",
		"stored flow version is not a valid flow",
	])
		expect(reasons).toContain(known);
	const missing = [...reasons].filter(
		(reason) =>
			!Object.hasOwn(REASONS, reason) ||
			!REASONS[reason].en ||
			!REASONS[reason]["pt-BR"],
	);
	expect(missing).toEqual([]);
});
