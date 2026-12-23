import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Automations } from "./Automations";
import { HeldEvents } from "./HeldEvents";
import { messages } from "./i18n";

afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
});

const held = (id: string, extra: object) => ({
	id,
	kind: "comment",
	contact_id: "k1",
	username: "ana",
	text: `link ${id}`,
	reason: "paused",
	received_at: "2030-01-01T10:00:00Z",
	paused_until: "2030-01-02T09:00:00Z",
	...extra,
});

function server(resumeStatus = 204) {
	const calls: string[] = [];
	vi.stubGlobal(
		"fetch",
		vi.fn(async (url: string, init?: RequestInit) => {
			calls.push(`${init?.method ?? "GET"} ${url}`);
			if (url.endsWith("/resume"))
				return new Response(null, { status: resumeStatus });
			if (url.endsWith("/automations")) return new Response("[]");
			const page = url.includes("cursor=")
				? {
						events: [
							held("e4", {
								contact_id: "k3",
								username: null,
								reason: "max_runs_per_hour",
								paused_until: null,
							}),
						],
						next_cursor: null,
					}
				: {
						events: [
							held("e1", {}),
							held("e2", { kind: "tap", text: null }),
							held("e3", { contact_id: "k2", username: "bia" }),
						],
						next_cursor: "123.abc",
					};
			return new Response(JSON.stringify(page));
		}),
	);
	return calls;
}

const show = (language: "en" | "pt-BR" = "en") =>
	render(
		<HeldEvents
			accountId="acc"
			t={messages[language]}
			language={language}
			onBack={() => {}}
		/>,
	);

it("opens from the automations screen and goes back", async () => {
	const calls = server();
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("Held events"));
	expect(await screen.findByText("“link e1”")).toBeTruthy();
	expect(calls).toContain("GET /api/accounts/acc/held-events");
	fireEvent.click(screen.getByText("Automations"));
	expect(await screen.findByText("New Quick Automation")).toBeTruthy();
});

it("lists held comments and taps with the reason, page by page", async () => {
	const calls = server();
	show();
	expect(await screen.findByText("“link e1”")).toBeTruthy();
	expect(screen.getByText("Tapped a button")).toBeTruthy();
	expect(screen.getAllByText("The contact is paused")).toHaveLength(3);
	expect(screen.getAllByText(/^Paused until .*2030/)).toHaveLength(3);
	fireEvent.click(screen.getByText("Load more"));
	expect(await screen.findByText("“link e4”")).toBeTruthy();
	expect(screen.getByText("Unknown contact")).toBeTruthy();
	expect(
		screen.getByText("Too many runs for this contact in the last hour"),
	).toBeTruthy();
	// The contact of the second page is not paused.
	expect(screen.getAllByText("Resume")).toHaveLength(3);
	expect(calls[1]).toBe("GET /api/accounts/acc/held-events?cursor=123.abc");
});

it("resumes a contact on all of its events, leaving others paused", async () => {
	const calls = server();
	show();
	fireEvent.click((await screen.findAllByLabelText("Resume @ana"))[0]);
	expect(
		await screen.findByText("Automations are on again for @ana."),
	).toBeTruthy();
	expect(calls[1]).toBe("POST /api/accounts/acc/contacts/k1/resume");
	expect(screen.queryByLabelText("Resume @ana")).toBeNull();
	expect(screen.getByLabelText("Resume @bia")).toBeTruthy();
});

it("keeps the contact paused when resuming fails", async () => {
	server(500);
	show();
	fireEvent.click(await screen.findByLabelText("Resume @bia"));
	expect(await screen.findByRole("alert")).toBeTruthy();
	expect(screen.getByLabelText("Resume @bia")).toBeTruthy();
});

it("speaks Brazilian Portuguese", async () => {
	server();
	show("pt-BR");
	expect(await screen.findByText("Eventos retidos")).toBeTruthy();
	expect(await screen.findByText("Tocou em um botão")).toBeTruthy();
	expect(screen.getAllByText("O contato está pausado")).toHaveLength(3);
	expect(screen.getAllByText("Retomar")).toHaveLength(3);
});
