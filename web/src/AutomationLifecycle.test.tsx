import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
	cleanup,
	fireEvent,
	render,
	screen,
	within,
} from "@testing-library/react";
import type { Automation } from "./generated/Automation";
import { Automations } from "./Automations";
import { messages } from "./i18n";

beforeEach(() => history.replaceState(null, "", "/automations"));
afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
});

const account = {
	id: "acc",
	username: "sample",
	picture: null,
	disconnected: false,
};

const base: Automation = {
	id: "a1",
	name: null,
	status: "active",
	template_id: "comment-to-dm-link",
	template_version: 1,
	toggles: {},
	answers: {
		post_scope: "specific",
		media_id: "8000000000000001",
		keywords: ["link"],
		exclude_keywords: [],
		include_replies: false,
		link_text: "Here it is",
		link_buttons: [{ title: "Open link", url: "https://example.com/guide" }],
	},
	live_version: 1,
	live_post_scope: "specific",
	live_media_id: "8000000000000001",
	has_unpublished_changes: false,
	draft_saved: true,
	revision: 1,
	created_at: "2030-01-01T00:00:00Z",
};

const automations: Automation[] = [
	base,
	{
		...base,
		id: "a2",
		status: "inactive",
		has_unpublished_changes: true,
		live_post_scope: "any",
		live_media_id: null,
	},
	{
		...base,
		id: "a3",
		status: "draft",
		live_version: null,
		live_post_scope: null,
		live_media_id: null,
		has_unpublished_changes: true,
		answers: { ...base.answers, media_id: "8000000000000009" },
	},
];

const post = {
	id: "8000000000000001",
	caption: "New guide",
	media_type: "IMAGE",
	media_product_type: "FEED",
	thumbnail_url: null,
	media_url: "https://example.com/1.jpg",
	permalink: null,
	timestamp: "2029-12-31T10:00:00+0000",
};

const json = (data: unknown, status = 200) =>
	new Response(data === null ? null : JSON.stringify(data), { status });

function server() {
	const calls: { method: string; url: string }[] = [];
	vi.stubGlobal(
		"fetch",
		vi.fn(async (url: string, init?: RequestInit) => {
			const method = init?.method ?? "GET";
			calls.push({ method, url });
			if (url.endsWith("/media")) return json([post]);
			if (method === "GET") return json(automations);
			if (method === "PATCH")
				return json({ ...base, name: JSON.parse(String(init?.body)).name });
			if (method === "DELETE") return json(null, 204);
			if (url.endsWith("/deactivate"))
				return json({ ...base, status: "inactive" });
			if (url.endsWith("/reactivate"))
				return json({ ...base, status: "active" });
			return json({}, 404);
		}),
	);
	return calls;
}

it("lists each automation with its status, post and unpublished changes", async () => {
	server();
	render(<Automations account={account} t={messages.en} language="en" />);
	const rows = await screen.findAllByRole("listitem");
	expect(rows.map((r) => r.textContent)).toEqual([
		expect.stringContaining("Active"),
		expect.stringContaining("on any post"),
		expect.stringContaining("on one post"),
	]);
	// The post's caption once the posts are loaded.
	await screen.findByText(/on the post “New guide”/);
	expect(rows[1].textContent).toContain("InactiveUnpublished changes");
	expect(rows[0].textContent).not.toContain("Unpublished");
	// A draft is all unpublished: no extra badge.
	expect(rows[2].textContent).not.toContain("Unpublished");
	expect(rows[2].textContent).toContain("Draft");
});

it("shows statuses in Brazilian Portuguese", async () => {
	server();
	render(
		<Automations account={account} t={messages["pt-BR"]} language="pt-BR" />,
	);
	await screen.findByText("Ativa");
	screen.getByText("Inativa");
	screen.getByText("Rascunho");
	screen.getByText(/em qualquer post/);
	screen.getByText("Alterações não publicadas");
});

const open = async (name: string) =>
	fireEvent.click(await screen.findByRole("link", { name: new RegExp(name) }));

it("deactivates and reactivates an automation from the editor", async () => {
	const calls = server();
	history.replaceState(null, "", "/automations/a1");
	render(<Automations account={account} t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("Deactivate"));
	const dialog = within(screen.getByRole("dialog"));
	dialog.getByText("Deactivate “link”?");
	expect(calls.some((c) => c.method === "POST")).toBe(false);
	fireEvent.click(dialog.getByRole("button", { name: "Deactivate" }));
	await screen.findByText(messages.en.deactivated);
	expect(calls.at(-1)).toEqual({
		method: "POST",
		url: "/api/accounts/acc/automations/a1/deactivate",
	});
	expect(screen.queryByRole("dialog")).toBeNull();
	screen.getByText("Inactive");
	// Publishing never reactivates.
	screen.getByText(messages.en.inactiveHint);
	expect(screen.queryByText("Publish")).toBeNull();

	// Nothing unpublished, so nothing to explain first.
	fireEvent.click(screen.getByText("Reactivate"));
	await screen.findByText(messages.en.activated);
	expect(calls.at(-1)?.url).toBe("/api/accounts/acc/automations/a1/reactivate");
	// Everything is live: there is nothing to publish until an edit.
	const publish = screen.getByText("Publish") as HTMLButtonElement;
	expect(publish.disabled).toBe(true);
	fireEvent.change(screen.getByLabelText("Message"), {
		target: { value: "New text" },
	});
	expect(publish.disabled).toBe(false);
});

it("switches automations on and off from the list", async () => {
	const calls = server();
	render(<Automations account={account} t={messages.en} language="en" />);
	const [first, second] = await screen.findAllByRole("switch");
	fireEvent.click(first);
	fireEvent.click(screen.getByText("Cancel"));
	expect(calls.some((c) => c.method === "POST")).toBe(false);
	fireEvent.click(first);
	fireEvent.click(
		within(screen.getByRole("dialog")).getByRole("button", {
			name: "Deactivate",
		}),
	);
	await screen.findByText(messages.en.deactivated);
	expect((first as HTMLInputElement).checked).toBe(false);
	// Reactivating with unpublished changes says which version comes back.
	fireEvent.click(second);
	screen.getByText(messages.en.ask.reactivate.body);
});

it("deletes only after a confirmation", async () => {
	const calls = server();
	render(<Automations account={account} t={messages.en} language="en" />);
	await open("New guide");
	fireEvent.click(await screen.findByText("Delete"));
	screen.getByText(messages.en.ask.delete.body);
	fireEvent.click(screen.getByText("Cancel"));
	expect(calls.some((c) => c.method === "DELETE")).toBe(false);

	fireEvent.click(screen.getByText("Delete"));
	fireEvent.click(screen.getByText("Delete permanently"));
	await screen.findByText("Automation deleted.");
	expect(calls.filter((c) => c.method === "DELETE")).toEqual([
		{ method: "DELETE", url: "/api/accounts/acc/automations/a1" },
	]);
	expect(location.pathname).toBe("/automations");
	expect(screen.getAllByRole("listitem")).toHaveLength(2);
});

it("asks for the deletion in Brazilian Portuguese", async () => {
	server();
	history.replaceState(null, "", "/automations/a2");
	render(
		<Automations account={account} t={messages["pt-BR"]} language="pt-BR" />,
	);
	await screen.findByText("Reativar");
	fireEvent.click(screen.getByText("Excluir"));
	screen.getByText(messages["pt-BR"].ask.delete.body);
	fireEvent.click(screen.getByText("Excluir permanentemente"));
	await screen.findByText("Automação excluída.");
});

it("names an automation when the field is left, and Escape gives up", async () => {
	const calls = server();
	history.replaceState(null, "", "/automations/a1");
	render(<Automations account={account} t={messages.en} language="en" />);
	const name = (await screen.findByLabelText(
		"Automation name",
	)) as HTMLInputElement;
	expect(name.placeholder).toBe("link");
	name.focus();
	fireEvent.change(name, { target: { value: "Nope" } });
	fireEvent.keyDown(name, { key: "Escape" });
	expect(name.value).toBe("");
	expect(calls.some((c) => c.method === "PATCH")).toBe(false);
	name.focus();
	fireEvent.change(name, { target: { value: "Travel guide" } });
	fireEvent.keyDown(name, { key: "Enter" });
	await screen.findByText("Name saved.");
	expect(calls.at(-1)).toEqual({
		method: "PATCH",
		url: "/api/accounts/acc/automations/a1",
	});
	fireEvent.click(screen.getByRole("link", { name: "Automations" }));
	await screen.findByText("Travel guide");
});

it("finds automations by name, keyword and status", async () => {
	vi.stubGlobal(
		"fetch",
		vi.fn(async (url: string) =>
			json(
				url.endsWith("/media")
					? [post]
					: [
							{ ...base, name: "Pão de queijo" },
							{
								...automations[1],
								answers: { ...base.answers, keywords: ["agenda"] },
							},
							automations[2],
						],
			),
		),
	);
	render(<Automations account={account} t={messages.en} language="en" />);
	const search = await screen.findByLabelText("Search by name or keyword");
	fireEvent.change(search, { target: { value: "PAO" } });
	expect(screen.getAllByRole("listitem")).toHaveLength(1);
	fireEvent.change(search, { target: { value: "agenda" } });
	expect(screen.getAllByRole("listitem")).toHaveLength(1);
	fireEvent.click(screen.getByRole("button", { name: /^Drafts/ }));
	expect(screen.queryByRole("listitem")).toBeNull();
	fireEvent.click(screen.getByText("Clear search and filters"));
	expect(screen.getAllByRole("listitem")).toHaveLength(3);
});

it("explains how it works while there is nothing yet, and retries a failure", async () => {
	const fetch = vi
		.fn()
		.mockResolvedValueOnce(json({}, 500))
		.mockResolvedValueOnce(json([]));
	vi.stubGlobal("fetch", fetch);
	render(<Automations account={account} t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("Retry"));
	await screen.findByText("Someone comments your keyword");
	screen.getByRole("button", { name: "New automation" });
});

it("says when the automation in the address does not exist", async () => {
	server();
	history.replaceState(null, "", "/automations/other");
	render(<Automations account={account} t={messages.en} language="en" />);
	await screen.findByText("Automation not found");
});

it("shows the published post, not the draft's, for live automations", async () => {
	const live = {
		...base,
		has_unpublished_changes: true,
		answers: { ...base.answers, post_scope: "any", media_id: null },
	};
	vi.stubGlobal(
		"fetch",
		vi.fn(async (url: string) =>
			url.endsWith("/media") ? json([post]) : json([live]),
		),
	);
	render(<Automations account={account} t={messages.en} language="en" />);
	await screen.findByText(/on the post “New guide”/);
	expect(screen.queryByText(/any post/)).toBeNull();
});

it("tells automations of the same template apart by their keywords", async () => {
	const withKeywords = (id: string, keywords: string[]) => ({
		...base,
		id,
		live_post_scope: "any",
		live_media_id: null,
		answers: { ...base.answers, keywords },
	});
	vi.stubGlobal(
		"fetch",
		vi.fn(async () =>
			json([
				withKeywords("a1", ["link", "guide"]),
				withKeywords("a2", ["ebook"]),
				withKeywords("a3", []),
			]),
		),
	);
	const { rerender } = render(
		<Automations account={account} t={messages.en} language="en" />,
	);
	const rows = await screen.findAllByRole("listitem");
	expect(rows[0].textContent).toContain(
		"When someone comments link or guide on any post",
	);
	expect(rows[1].textContent).toContain("When someone comments ebook");
	// A new draft has none yet.
	expect(rows[2].textContent).toContain("Choose a keyword to continue.");

	rerender(
		<Automations account={account} t={messages["pt-BR"]} language="pt-BR" />,
	);
	expect(rows[1].textContent).toContain("Quando comentarem ebook");
});
