import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { Automation } from "./generated/Automation";
import { Automations } from "./Automations";
import { messages } from "./i18n";

afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
});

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
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	const rows = await screen.findAllByRole("listitem");
	expect(rows.map((r) => r.textContent)).toEqual([
		expect.stringContaining("Active"),
		expect.stringContaining("Any post"),
		expect.stringContaining("Post 8000000000000009"),
	]);
	// The post's caption once the posts are loaded.
	await screen.findByText("New guide");
	expect(rows[1].textContent).toContain("Unpublished changesInactive");
	expect(rows[0].textContent).not.toContain("Unpublished");
	// A draft is all unpublished: no extra badge.
	expect(rows[2].textContent).not.toContain("Unpublished");
	expect(rows[2].textContent).toContain("Draft");
});

it("shows statuses in Brazilian Portuguese", async () => {
	server();
	render(
		<Automations accountId="acc" t={messages["pt-BR"]} language="pt-BR" />,
	);
	await screen.findByText("Ativa");
	screen.getByText("Inativa");
	screen.getByText("Rascunho");
	screen.getByText("Qualquer post");
	screen.getByText("Alterações não publicadas");
});

it("deactivates and reactivates an automation", async () => {
	const calls = server();
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("Active"));
	fireEvent.click(screen.getByText("Deactivate"));
	await screen.findByText(
		"Inactive: comments no longer start this automation. Runs in progress were cancelled.",
	);
	expect(calls.at(-1)).toEqual({
		method: "POST",
		url: "/api/accounts/acc/automations/a1/deactivate",
	});
	screen.getByText("Inactive");
	// Publishing never reactivates.
	screen.getByText("Reactivate to publish changes.");
	expect(screen.queryByText("Publish changes")).toBeNull();

	fireEvent.click(screen.getByText("Reactivate"));
	await screen.findByText("Active: matching comments now get the link.");
	expect(calls.at(-1)).toEqual({
		method: "POST",
		url: "/api/accounts/acc/automations/a1/reactivate",
	});
	screen.getByText("Deactivate");
	screen.getByText("Publish changes");
});

it("deletes only after a confirmation", async () => {
	const calls = server();
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("Active"));

	fireEvent.click(screen.getByText("Delete"));
	screen.getByText(
		"Delete this automation permanently? Runs in progress are cancelled and this can’t be undone.",
	);
	fireEvent.click(screen.getByText("Cancel"));
	expect(calls.some((c) => c.method === "DELETE")).toBe(false);

	fireEvent.click(screen.getByText("Delete"));
	fireEvent.click(screen.getByText("Delete permanently"));
	await screen.findByText("Automation deleted.");
	expect(calls.filter((c) => c.method === "DELETE")).toEqual([
		{ method: "DELETE", url: "/api/accounts/acc/automations/a1" },
	]);
	expect(screen.getAllByRole("listitem")).toHaveLength(2);
	expect(screen.queryByText("Active")).toBeNull();
});

it("asks for the deletion in Brazilian Portuguese", async () => {
	server();
	render(
		<Automations accountId="acc" t={messages["pt-BR"]} language="pt-BR" />,
	);
	fireEvent.click(await screen.findByText("Inativa"));
	screen.getByText("Reativar");
	fireEvent.click(screen.getByText("Excluir"));
	screen.getByText(
		"Excluir esta automação permanentemente? As execuções em andamento são canceladas e isso não pode ser desfeito.",
	);
	fireEvent.click(screen.getByText("Excluir permanentemente"));
	await screen.findByText("Automação excluída.");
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
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	await screen.findByText("New guide");
	expect(screen.queryByText("Any post")).toBeNull();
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
		<Automations accountId="acc" t={messages.en} language="en" />,
	);
	const rows = await screen.findAllByRole("listitem");
	expect(rows[0].textContent).toContain("Keywords: link, guide");
	// The whole list stays reachable when the row truncates it.
	screen.getByTitle("link, guide");
	expect(rows[1].textContent).toContain("Keywords: ebook");
	// A new draft has none yet: no empty label.
	expect(rows[2].textContent).not.toContain("Keywords");

	rerender(
		<Automations accountId="acc" t={messages["pt-BR"]} language="pt-BR" />,
	);
	expect(rows[1].textContent).toContain("Palavras-chave: ebook");
});
