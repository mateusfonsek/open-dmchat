import { afterEach, expect, it, vi } from "vitest";
import {
	act,
	cleanup,
	fireEvent,
	render,
	screen,
} from "@testing-library/react";
import { HeldEvents } from "./HeldEvents";
import { messages } from "./i18n";

afterEach(() => {
	cleanup();
	vi.useRealTimers();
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
	let cleared = false;
	vi.stubGlobal(
		"fetch",
		vi.fn(async (url: string, init?: RequestInit) => {
			calls.push(`${init?.method ?? "GET"} ${url}`);
			if (init?.method === "DELETE") {
				cleared = true;
				return new Response(null, { status: 204 });
			}
			if (url.endsWith("/resume"))
				return new Response(null, { status: resumeStatus });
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
			const events = page.events.filter(
				(e) => e.paused_until || !(cleared || url.includes("paused=true")),
			);
			return new Response(
				JSON.stringify({ ...page, events, paused_contacts: 2 }),
			);
		}),
	);
	return calls;
}

/** Opens the screen; `all` leaves the paused view it opens on. */
const show = (language: "en" | "pt-BR" = "en", all = true) => {
	render(
		<HeldEvents accountId="acc" t={messages[language]} language={language} />,
	);
	if (all) fireEvent.click(screen.getByText(messages[language].held.views.all));
};

it("lists held comments and taps with the reason, page by page", async () => {
	const calls = server();
	show();
	expect(await screen.findByText("“link e1”")).toBeTruthy();
	expect(screen.getByText("Tapped a button")).toBeTruthy();
	expect(screen.getAllByText("The contact was paused")).toHaveLength(3);
	expect(screen.getAllByText(/^Paused until .*2030/)).toHaveLength(3);
	fireEvent.click(screen.getByText("Load more"));
	expect(await screen.findByText("“link e4”")).toBeTruthy();
	expect(screen.getByText("Unknown contact")).toBeTruthy();
	expect(
		screen.getByText("Too many runs for this contact in the last hour"),
	).toBeTruthy();
	// The contact of the second page is not paused.
	expect(screen.getAllByText("Resume")).toHaveLength(3);
	expect(calls[2]).toBe("GET /api/accounts/acc/held-events?cursor=123.abc");
});

it("resumes a contact on all of its events, leaving others paused", async () => {
	const calls = server();
	show();
	fireEvent.click((await screen.findAllByLabelText("Resume @ana"))[0]);
	fireEvent.click(screen.getByText("Resume contact"));
	expect(
		await screen.findByText("Automations are on again for @ana."),
	).toBeTruthy();
	expect(calls[2]).toBe("POST /api/accounts/acc/contacts/k1/resume");
	expect(screen.queryByLabelText("Resume @ana")).toBeNull();
	expect(screen.getByLabelText("Resume @bia")).toBeTruthy();
	// The reason tells what happened then, not how the contact stands now.
	expect(screen.getAllByText("The contact was paused")).toHaveLength(3);
	expect(screen.getAllByText(/^Paused until/)).toHaveLength(1);
});

it("keeps the contact paused when resuming fails", async () => {
	server(500);
	show();
	fireEvent.click(await screen.findByLabelText("Resume @bia"));
	fireEvent.click(screen.getByText("Resume contact"));
	expect(await screen.findByRole("alert")).toBeTruthy();
	expect(screen.getByLabelText("Resume @bia")).toBeTruthy();
});

it("speaks Brazilian Portuguese", async () => {
	server();
	show("pt-BR");
	expect(await screen.findByText("Eventos retidos")).toBeTruthy();
	expect(await screen.findByText("Tocou em um botão")).toBeTruthy();
	expect(screen.getAllByText("O contato estava pausado")).toHaveLength(3);
	expect(screen.getAllByText("Retomar")).toHaveLength(3);
});

it("hides the deadline and Resume of loaded rows when the pause ends", async () => {
	vi.useFakeTimers({ now: new Date("2030-01-02T08:59:59Z") });
	server();
	show();
	await act(() => vi.advanceTimersByTimeAsync(0));
	expect(screen.getAllByText("Resume")).toHaveLength(3);
	fireEvent.click(screen.getByText("Load more"));
	await act(() => vi.advanceTimersByTimeAsync(500));
	expect(screen.getAllByText("Resume")).toHaveLength(3);
	await act(() => vi.advanceTimersByTimeAsync(600));
	expect(screen.queryByText("Resume")).toBeNull();
	expect(screen.queryByText(/^Paused until/)).toBeNull();
	expect(screen.getAllByText("The contact was paused")).toHaveLength(3);
});

it("keeps a pause longer than the longest timer", async () => {
	vi.useFakeTimers({ now: new Date("2029-12-03T09:00:00Z") });
	server();
	show();
	await act(() => vi.advanceTimersByTimeAsync(0));
	await act(() => vi.advanceTimersByTimeAsync(1000));
	expect(screen.getAllByText("Resume")).toHaveLength(3);
	// Two steps: the second timer is set once the first one has rendered.
	await act(() => vi.advanceTimersByTimeAsync(2 ** 31));
	expect(screen.getAllByText("Resume")).toHaveLength(3);
	await act(() => vi.advanceTimersByTimeAsync(30 * 24 * 3600 * 1000 - 2 ** 31));
	expect(screen.queryByText("Resume")).toBeNull();
});

it("reloads on window focus without a stale answer undoing a resume", async () => {
	const calls = server();
	show();
	await screen.findByText("“link e1”");
	let answer = (_: Response) => {};
	vi.mocked(fetch).mockImplementationOnce(async (url) => {
		calls.push(`GET ${url}`);
		return new Promise<Response>((resolve) => {
			answer = resolve;
		});
	});
	const stale = new Response(
		JSON.stringify({ events: [held("e1", {})], next_cursor: null }),
	);
	fireEvent.focus(window);
	expect(calls[2]).toBe("GET /api/accounts/acc/held-events");
	fireEvent.click(screen.getAllByLabelText("Resume @ana")[0]);
	fireEvent.click(screen.getByText("Resume contact"));
	await screen.findByText("Automations are on again for @ana.");
	await act(async () => answer(stale));
	expect(screen.queryByLabelText("Resume @ana")).toBeNull();
	expect(screen.getByText("“link e3”")).toBeTruthy();

	// The next focus shows what the server says now.
	vi.mocked(fetch).mockResolvedValueOnce(
		new Response(
			JSON.stringify({ events: [held("e9", {})], next_cursor: null }),
		),
	);
	fireEvent.focus(window);
	expect(await screen.findByText("“link e9”")).toBeTruthy();
	expect(screen.queryByText("“link e3”")).toBeNull();
});

it("opens on contacts paused now and drops them once resumed", async () => {
	const calls = server();
	show("en", false);
	expect(await screen.findByText("“link e1”")).toBeTruthy();
	expect(calls).toEqual(["GET /api/accounts/acc/held-events?paused=true"]);
	expect(screen.queryByText("Clear history")).toBeNull();
	fireEvent.click(screen.getAllByLabelText("Resume @ana")[0]);
	fireEvent.click(screen.getByText("Resume contact"));
	await screen.findByText("Automations are on again for @ana.");
	expect(screen.queryByText("“link e1”")).toBeNull();
	expect(screen.getByLabelText("Resume @bia")).toBeTruthy();
	fireEvent.click(screen.getByText("Load more"));
	await vi.waitFor(() =>
		expect(calls.at(-1)).toBe(
			"GET /api/accounts/acc/held-events?paused=true&cursor=123.abc",
		),
	);
});

it("clears the history after a confirmation, keeping paused contacts", async () => {
	const calls = server();
	show();
	fireEvent.click(await screen.findByText("Load more"));
	await screen.findByText("“link e4”");
	fireEvent.click(screen.getByText("Clear history"));
	fireEvent.click(screen.getByText("Cancel"));
	expect(calls.some((c) => c.startsWith("DELETE"))).toBe(false);
	fireEvent.click(screen.getByText("Clear history"));
	const buttons = screen.getAllByText("Clear history");
	fireEvent.click(buttons[buttons.length - 1]);
	await screen.findByText("History cleared.");
	expect(calls).toContain("DELETE /api/accounts/acc/held-events");
	expect(screen.queryByText("“link e4”")).toBeNull();
	expect(screen.getByText("“link e1”")).toBeTruthy();
	// Nothing left to clear.
	expect(screen.queryByText("Clear history")).toBeNull();
});
