import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Activity, timeline } from "./Activity";
import type { Automation } from "./generated/Automation";
import type { RunDetail } from "./generated/RunDetail";
import { useRoute } from "./router";
import { messages } from "./i18n";
import { reasonText } from "./reasons";

beforeEach(() => history.replaceState(null, "", "/automations/aut/activity"));
afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
});

const json = (data: unknown, status = 200) =>
	new Response(JSON.stringify(data), { status });

const summary = (id: string, extra: object) => ({
	id,
	outcome: "completed",
	started_by: "comment",
	cancel_reason: null,
	error: null,
	username: `contact_${id}`,
	failed_messages: 0,
	unknown_messages: 0,
	started_at: "2030-01-01T10:00:00Z",
	ended_at: "2030-01-01T10:00:01Z",
	...extra,
});

const detail = {
	...summary("r1", {}),
	flow_version: 2,
	comment_text: "link please",
	steps: [
		{
			node_id: "n1",
			node_type: "like_comment",
			executed_at: "2030-01-01T10:00:00Z",
		},
		{
			node_id: "n2",
			node_type: "send_message",
			executed_at: "2030-01-01T10:00:00Z",
		},
	],
	messages: [
		{
			id: "m1",
			node_id: "n1",
			kind: "like",
			status: "sent",
			text: null,
			error_reason: null,
			error_code: null,
			error_subcode: null,
			queued_at: "2030-01-01T10:00:00Z",
			sent_at: "2030-01-01T10:00:01Z",
		},
		{
			id: "m2",
			node_id: "n2",
			kind: "private_reply",
			status: "failed",
			text: "Here is the guide",
			error_reason: "private reply already used",
			error_code: -1,
			error_subcode: 2534023,
			queued_at: "2030-01-01T10:00:00Z",
			sent_at: null,
		},
		{
			id: "m3",
			node_id: "n2",
			kind: "message",
			status: "unknown",
			text: "Follow-up",
			error_reason: "delivery unknown after transport error",
			error_code: null,
			error_subcode: null,
			queued_at: "2030-01-01T10:00:00Z",
			sent_at: null,
		},
	],
};

function server() {
	const urls: string[] = [];
	vi.stubGlobal(
		"fetch",
		vi.fn(async (url: string) => {
			urls.push(url);
			if (url.endsWith("/runs/r1")) return json(detail);
			if (url.includes("cursor=")) {
				return json({
					runs: [
						summary("r4", {
							outcome: "failed",
							error: "engine broke",
							started_by: "tap",
						}),
					],
					next_cursor: null,
				});
			}
			return json({
				runs: [
					summary("r1", { failed_messages: 1, unknown_messages: 1 }),
					summary("r2", {
						outcome: "cancelled",
						cancel_reason: "superseded",
					}),
					summary("r3", {
						outcome: "cancelled",
						cancel_reason: "a_future_reason",
						username: null,
					}),
				],
				next_cursor: "123.abc",
			});
		}),
	);
	return urls;
}

const automation: Automation = {
	id: "aut",
	name: "Travel guide",
	status: "active",
	template_id: "comment-to-dm-link",
	template_version: 1,
	toggles: {},
	answers: { post_scope: "any", media_id: null, keywords: ["guide"] },
	live_version: 1,
	live_post_scope: "any",
	live_media_id: null,
	has_unpublished_changes: false,
	draft_saved: true,
	revision: 1,
	created_at: "2030-01-01T00:00:00Z",
};

function Routed({ language }: { language: "en" | "pt-BR" }) {
	const route = useRoute();
	return (
		<Activity
			accountId="acc"
			automation={automation}
			runId={route.name === "activity" ? route.run : undefined}
			t={messages[language]}
			language={language}
		/>
	);
}
const show = (language: "en" | "pt-BR" = "en") =>
	render(<Routed language={language} />);

it("lists runs with contact, outcome and readable reasons, newest page first", async () => {
	const urls = server();
	show();
	expect(await screen.findByText("@contact_r1")).toBeTruthy();
	expect(urls[0]).toBe("/api/accounts/acc/automations/aut/runs");
	expect(screen.getByText("1 not sent")).toBeTruthy();
	// A lost answer is not claimed as "not sent".
	expect(screen.getByText("1 delivery unknown")).toBeTruthy();
	expect(screen.getByText("A newer run started for this contact")).toBeTruthy();
	// An unknown reason is shown as stored, and a missing username is named.
	expect(screen.getByText("a_future_reason")).toBeTruthy();
	expect(screen.getByText("Unknown contact")).toBeTruthy();
	fireEvent.click(screen.getByText("Load more"));
	expect(await screen.findByText("engine broke")).toBeTruthy();
	expect(screen.getAllByText("A button tap")).toHaveLength(1);
	expect(urls[1]).toBe("/api/accounts/acc/automations/aut/runs?cursor=123.abc");
	expect(screen.getByText("@contact_r1")).toBeTruthy();
	expect(screen.queryByText("Load more")).toBeNull();
});

it("opens a run with its steps, messages and send errors", async () => {
	server();
	show();
	fireEvent.click(await screen.findByText("@contact_r1"));
	expect(await screen.findByText("“link please”")).toBeTruthy();
	expect(screen.getByText("A comment")).toBeTruthy();
	const steps = screen.getAllByRole("listitem").map((li) => li.textContent);
	expect(steps[0]).toContain("“link please”");
	expect(steps[1]).toContain("Like the comment");
	expect(steps[1]).toContain("Sent");
	expect(steps[2]).toContain("Send a message");
	expect(steps[2]).toContain("Here is the guide");
	expect(screen.getByText("Private reply")).toBeTruthy();
	expect(screen.getByText("Here is the guide")).toBeTruthy();
	expect(
		screen.getByText(
			"This comment already got its private reply (Instagram error -1/2534023)",
		),
	).toBeTruthy();
	expect(screen.getByText("Delivery unknown")).toBeTruthy();
	expect(
		screen.getByText(
			"Instagram’s answer was lost; it may have delivered the message",
		),
	).toBeTruthy();
	expect(screen.getAllByText("Not sent")).toHaveLength(1);
	fireEvent.click(screen.getByText("Activity"));
	expect(await screen.findByText("@contact_r2")).toBeTruthy();
});

it("deals the messages of a repeated step in order and keeps the rest", () => {
	const step = (node_id: string) => ({
		node_id,
		node_type: "send_message",
		executed_at: "2030-01-01T10:00:00Z",
	});
	const message = (id: string, node_id: string | null) =>
		({ ...detail.messages[0], id, node_id }) as RunDetail["messages"][0];
	const { entries, rest } = timeline({
		steps: [step("a"), step("b"), step("a")],
		messages: [
			message("1", "a"),
			message("2", "a"),
			message("3", "a"),
			message("4", null),
			message("5", "gone"),
		],
	});
	expect(entries.map((e) => e.messages.map((m) => m.id))).toEqual([
		["1"],
		[],
		["2", "3"],
	]);
	expect(rest.map((m) => m.id)).toEqual(["4", "5"]);
});

it("speaks Brazilian Portuguese", async () => {
	server();
	show("pt-BR");
	expect(
		await screen.findByText(
			"Uma execução mais recente começou para este contato",
		),
	).toBeTruthy();
	expect(screen.getAllByText("Cancelada")).toHaveLength(2);
	expect(screen.getByText("Carregar mais")).toBeTruthy();
});

it("maps every reason in both languages and leaves unknown ones as stored", () => {
	for (const reason of [
		"superseded",
		"human_reply",
		"max_steps_per_run",
		"automation_deactivated",
		"automation_deleted",
		"paused",
		"max_runs_per_hour",
		"messaging window closed",
	]) {
		expect(reasonText(reason, "en")).not.toBe(reason);
		expect(reasonText(reason, "pt-BR")).not.toBe(reasonText(reason, "en"));
	}
	expect(reasonText("constructor", "en")).toBe("constructor");
	expect(reasonText("something new", "pt-BR")).toBe("something new");
});
