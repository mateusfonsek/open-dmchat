import answers from "../../crates/test-support/tests/fixtures/link-answers.json";
import { afterEach, expect, it, vi } from "vitest";
import {
	cleanup,
	fireEvent,
	render,
	screen,
	waitFor,
} from "@testing-library/react";
import { Automations } from "./Automations";
import { messages } from "./i18n";

afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
});

const draft = {
	id: "a1",
	name: null,
	status: "draft",
	template_id: "comment-to-dm-link",
	template_version: 1,
	toggles: {
		like_comment: false,
		public_reply: false,
		welcome_message: false,
		ask_to_follow: false,
	},
	answers: {
		post_scope: "specific",
		media_id: null,
		keywords: [],
		exclude_keywords: [],
		include_replies: false,
		public_reply_variants: ["Sent!", "Check your DMs", "Done!"],
		welcome_text: "Hi!",
		welcome_button_title: "Send me the link",
		follow_text: "Follow us, then tap below.",
		follow_button_title: "I’m following",
		link_text: "Here’s the link you asked for 👇",
		link_buttons: [{ title: "Open link", url: "" }],
	},
	live_version: null,
	has_unpublished_changes: true,
	draft_saved: false,
	revision: 0,
	created_at: "2030-01-01T00:00:00Z",
};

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
	new Response(JSON.stringify(data), { status });

function server(override?: (method: string) => Response | undefined) {
	const calls: { method: string; url: string; body?: unknown }[] = [];
	const fetch = vi.fn(async (url: string, init?: RequestInit) => {
		const method = init?.method ?? "GET";
		const body = init?.body ? JSON.parse(String(init.body)) : undefined;
		calls.push({ method, url, body });
		const replaced = override?.(method);
		if (replaced) return replaced;
		if (url.endsWith("/media")) return json([post]);
		if (method === "GET") return json([]);
		if (method === "POST" && url.endsWith("/automations"))
			return json(draft, 201);
		if (method === "PUT")
			return json({
				...draft,
				answers: body.answers,
				draft_saved: true,
				revision: 1,
			});
		if (url.endsWith("/activate"))
			return json({
				...draft,
				status: "active",
				live_version: 1,
				has_unpublished_changes: false,
			});
		return json({}, 404);
	});
	vi.stubGlobal("fetch", fetch);
	return calls;
}

it("creates the automation, blocks invalid input and activates the link message", async () => {
	const calls = server();
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("New Quick Automation"));
	await screen.findByText("New guide");
	expect(calls[1]).toMatchObject({
		method: "POST",
		body: { template_id: "comment-to-dm-link", language: "en" },
	});

	// Nothing is sent while the form breaks Instagram's limits.
	fireEvent.change(screen.getByLabelText("Message"), {
		target: { value: "a".repeat(641) },
	});
	fireEvent.click(screen.getByText("Activate"));
	await screen.findByText("Too long: at most 640 characters.");
	screen.getByText("Some fields need attention.");
	expect(calls.some((c) => c.method === "PUT")).toBe(false);

	fireEvent.click(screen.getByText("New guide"));
	fireEvent.change(screen.getByLabelText("Keywords"), {
		target: { value: "link, guide" },
	});
	fireEvent.change(screen.getByLabelText("Message"), {
		target: { value: "Here it is" },
	});
	fireEvent.change(screen.getByLabelText("Link (https://)"), {
		target: { value: "https://example.com/guide" },
	});
	fireEvent.click(screen.getByText("Add a button"));
	fireEvent.click(screen.getByText("Add a button"));
	expect(screen.queryByText("Add a button")).toBeNull();
	fireEvent.click(screen.getAllByLabelText("Remove button")[2]);
	fireEvent.click(screen.getAllByLabelText("Remove button")[1]);
	fireEvent.click(screen.getByText("Activate"));
	await screen.findByText("Active: matching comments now get the link.");

	const put = calls.find((c) => c.method === "PUT");
	expect(put?.body).toMatchObject({
		toggles: draft.toggles,
		answers: {
			post_scope: "specific",
			media_id: post.id,
			keywords: ["link", "guide"],
			link_text: "Here it is",
			link_buttons: [{ title: "Open link", url: "https://example.com/guide" }],
		},
	});
	expect(calls.at(-1)).toMatchObject({
		method: "POST",
		url: "/api/accounts/acc/automations/a1/activate",
		body: { revision: 1 },
	});
	screen.getByText("Active");
});

it("saves comment filters, toggles and edited public replies", async () => {
	const calls = server();
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("New Quick Automation"));
	fireEvent.click(await screen.findByText("Any post"));
	const fill = (name: string, value: string) =>
		fireEvent.change(screen.getByLabelText(name), { target: { value } });
	fill("Keywords", "link");
	fill("Exclude keywords", "no, stop");
	fill("Link (https://)", "https://example.com");
	fireEvent.click(screen.getByLabelText("Include replies in comment threads"));
	fireEvent.click(screen.getByLabelText("Like the comment"));
	expect(screen.queryByLabelText("Reply 1")).toBeNull();
	fireEvent.click(screen.getByLabelText("Reply publicly"));
	expect(screen.queryByText("Add a reply")).toBeNull();
	fireEvent.click(screen.getAllByLabelText("Remove reply")[1]);
	fireEvent.click(screen.getByText("Add a reply"));
	fireEvent.click(screen.getByText("Save draft"));
	expect(calls.some((c) => c.method === "PUT")).toBe(false);
	fill("Reply 3", "Here you go!");
	fireEvent.click(screen.getByText("Save draft"));
	await screen.findByText("Draft saved.");
	expect(calls.find((c) => c.method === "PUT")?.body).toMatchObject({
		toggles: { ...draft.toggles, like_comment: true, public_reply: true },
		answers: {
			exclude_keywords: ["no", "stop"],
			include_replies: true,
			public_reply_variants: ["Sent!", "Done!", "Here you go!"],
		},
	});
});

it("shows the server's field errors in Brazilian Portuguese", async () => {
	server((method) =>
		method === "PUT"
			? json(
					{
						errors: [
							{
								field: "link_buttons",
								index: 0,
								part: "url",
								code: "invalid_url",
								limit: null,
								unit: null,
							},
						],
					},
					422,
				)
			: undefined,
	);
	render(
		<Automations accountId="acc" t={messages["pt-BR"]} language="pt-BR" />,
	);
	fireEvent.click(await screen.findByText("Nova Automação Rápida"));
	fireEvent.click(await screen.findByText("Qualquer post"));
	fireEvent.change(screen.getByLabelText("Palavras-chave"), {
		target: { value: "link" },
	});
	fireEvent.change(screen.getByLabelText("Link (https://)"), {
		target: { value: "https://example.com" },
	});
	fireEvent.click(screen.getByText("Salvar rascunho"));
	await screen.findByText("Use um link completo com https:// e sem espaços.");
	await waitFor(() => screen.getByText("Alguns campos precisam de atenção."));
});

it("locks the form while a save is pending, so no edit is confirmed unsaved", async () => {
	let release: (r: Response) => void = () => {};
	server();
	const fetch = globalThis.fetch as ReturnType<typeof vi.fn>;
	const answer = fetch.getMockImplementation() as (
		url: string,
		init?: RequestInit,
	) => Promise<Response>;
	fetch.mockImplementation((url: string, init?: RequestInit) =>
		init?.method === "PUT"
			? new Promise<Response>((resolve) => {
					release = resolve;
				})
			: answer(url, init),
	);
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("New Quick Automation"));
	fireEvent.click(await screen.findByText("Any post"));
	fireEvent.change(screen.getByLabelText("Keywords"), {
		target: { value: "link" },
	});
	const url = screen.getByLabelText("Link (https://)") as HTMLInputElement;
	fireEvent.change(url, { target: { value: "https://example.com/a" } });
	fireEvent.click(screen.getByText("Save draft"));

	await waitFor(() => expect(url.closest("fieldset")?.disabled).toBe(true));
	expect(
		(
			screen
				.getByLabelText("Keywords")
				.closest("fieldset") as HTMLFieldSetElement
		).disabled,
	).toBe(true);

	release(
		json({
			...draft,
			answers: { ...draft.answers, post_scope: "any" },
			draft_saved: true,
			revision: 1,
		}),
	);
	await screen.findByText("Draft saved.");
	expect(url.closest("fieldset")?.disabled).toBe(false);
	expect(url.value).toBe("https://example.com/a");
});

it("reports a save made elsewhere instead of activating it", async () => {
	server();
	const fetch = globalThis.fetch as ReturnType<typeof vi.fn>;
	const answer = fetch.getMockImplementation() as (
		url: string,
		init?: RequestInit,
	) => Promise<Response>;
	fetch.mockImplementation(async (url: string, init?: RequestInit) =>
		url.endsWith("/activate") ? json({}, 409) : answer(url, init),
	);
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("New Quick Automation"));
	fireEvent.click(await screen.findByText("Any post"));
	fireEvent.change(screen.getByLabelText("Keywords"), {
		target: { value: "link" },
	});
	fireEvent.change(screen.getByLabelText("Link (https://)"), {
		target: { value: "https://example.com" },
	});
	fireEvent.click(screen.getByText("Activate"));
	await screen.findByText(
		"This automation was changed somewhere else. Reload to see the latest version.",
	);
	screen.getByText("Draft");
});

it("keeps edited welcome fields when toggled off and on", async () => {
	const calls = server();
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("New Quick Automation"));
	fireEvent.click(await screen.findByText("Any post"));
	const toggle = screen.getByLabelText(messages.en.welcomeToggle);
	fireEvent.click(toggle);
	fireEvent.change(screen.getByDisplayValue("Hi!"), {
		target: { value: "Welcome!" },
	});
	fireEvent.change(screen.getByDisplayValue("Send me the link"), {
		target: { value: "Continue" },
	});
	fireEvent.click(toggle);
	expect(screen.queryByLabelText(messages.en.welcomeTitle)).toBeNull();
	fireEvent.click(toggle);
	fireEvent.change(screen.getByLabelText("Keywords"), {
		target: { value: "link" },
	});
	fireEvent.change(screen.getByLabelText("Link (https://)"), {
		target: { value: "https://example.com" },
	});
	fireEvent.click(screen.getByText("Save draft"));
	await screen.findByText("Draft saved.");
	expect(calls.find((c) => c.method === "PUT")?.body).toMatchObject({
		toggles: { welcome_message: true },
		answers: { welcome_text: "Welcome!", welcome_button_title: "Continue" },
	});
});

it("locks ask to follow while the welcome message is off", async () => {
	const calls = server();
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("New Quick Automation"));
	fireEvent.click(await screen.findByText("Any post"));
	const welcome = screen.getByLabelText(messages.en.welcomeToggle);
	const follow = screen.getByLabelText(
		messages.en.askToFollowToggle,
	) as HTMLInputElement;
	expect(follow.disabled).toBe(true);
	expect(follow.checked).toBe(false);
	screen.getByText(messages.en.askToFollowLocked);
	expect(screen.queryByLabelText(messages.en.followTitle)).toBeNull();

	fireEvent.click(welcome);
	expect(follow.disabled).toBe(false);
	expect(screen.queryByText(messages.en.askToFollowLocked)).toBeNull();
	fireEvent.click(follow);
	expect(follow.checked).toBe(true);
	fireEvent.change(screen.getByLabelText(messages.en.followTitle), {
		target: { value: "x".repeat(21) },
	});
	screen.getByText("21/20");

	// Turning the welcome message off turns the follow gate off and locks it.
	fireEvent.click(welcome);
	expect(follow.checked).toBe(false);
	expect(follow.disabled).toBe(true);
	screen.getByText(messages.en.askToFollowLocked);
	expect(screen.queryByLabelText(messages.en.followTitle)).toBeNull();

	fireEvent.click(welcome);
	fireEvent.click(follow);
	fireEvent.change(screen.getByLabelText(messages.en.followTitle), {
		target: { value: "Done" },
	});
	fireEvent.change(screen.getByLabelText("Keywords"), {
		target: { value: "link" },
	});
	fireEvent.change(screen.getByLabelText("Link (https://)"), {
		target: { value: "https://example.com" },
	});
	fireEvent.click(screen.getByText("Save draft"));
	await screen.findByText("Draft saved.");
	expect(calls.find((c) => c.method === "PUT")?.body).toMatchObject({
		toggles: { welcome_message: true, ask_to_follow: true },
		answers: { follow_button_title: "Done" },
	});
});

it("opens each automation's Activity from the list and from the editor", async () => {
	const calls: string[] = [];
	vi.stubGlobal(
		"fetch",
		vi.fn(async (url: string) => {
			calls.push(url);
			if (url.endsWith("/media")) return json([post]);
			if (url.endsWith("/runs")) return json({ runs: [], next_cursor: null });
			return json([draft]);
		}),
	);
	render(<Automations accountId="acc" t={messages.en} language="en" />);
	fireEvent.click(await screen.findByText("Activity"));
	await screen.findByText("No runs yet. Matching comments will show up here.");
	expect(calls).toContain("/api/accounts/acc/automations/a1/runs");
	fireEvent.click(screen.getByText("Automations"));
	fireEvent.click(await screen.findByText("Comment → DM link"));

	// Unsaved edits survive a visit to the Activity.
	fireEvent.change(await screen.findByLabelText("Message"), {
		target: { value: "Unsaved text" },
	});
	fireEvent.click(screen.getByRole("button", { name: "Activity" }));
	await screen.findByText("No runs yet. Matching comments will show up here.");
	fireEvent.click(screen.getByRole("button", { name: "Comment → DM link" }));
	expect((screen.getByLabelText("Message") as HTMLTextAreaElement).value).toBe(
		"Unsaved text",
	);
	expect(
		screen.queryByText("No runs yet. Matching comments will show up here."),
	).toBeNull();
});

it.each(Array.from({ length: 16 }, (_, mask) => mask))(
	"submits the API fixture for toggle mask %i and locks impossible choices",
	async (mask) => {
		const calls = server((method) =>
			method === "POST" ? json({ ...draft, answers }, 201) : undefined,
		);
		const t = messages.en;
		render(<Automations accountId="acc" t={t} language="en" />);
		fireEvent.click(await screen.findByText(t.newAutomation));
		await screen.findByText(post.caption);
		for (const [index, label] of [
			t.likeComment,
			t.publicReply,
			t.welcomeToggle,
			t.askToFollowToggle,
		].entries()) {
			if (mask & (1 << index)) fireEvent.click(screen.getByLabelText(label));
		}
		const welcome = Boolean(mask & 4);
		expect(
			(screen.getByLabelText(t.askToFollowToggle) as HTMLInputElement).disabled,
		).toBe(!welcome);
		fireEvent.click(screen.getByText("Save draft"));
		await screen.findByText(t.saved);
		expect(calls.filter((c) => c.method === "PUT").map((c) => c.body)).toEqual([
			{
				answers,
				toggles: {
					like_comment: Boolean(mask & 1),
					public_reply: Boolean(mask & 2),
					welcome_message: welcome,
					ask_to_follow: welcome && Boolean(mask & 8),
				},
			},
		]);
	},
);

it.each(["en", "pt-BR"] as const)(
	"places server errors beside the affected fields in %s",
	async (language) => {
		const t = messages[language];
		const toggles = {
			like_comment: true,
			public_reply: true,
			welcome_message: true,
			ask_to_follow: true,
		};
		const fields = [
			"post_scope",
			"media_id",
			"keywords",
			"exclude_keywords",
			"include_replies",
			...Object.keys(toggles),
			"public_reply_variants",
			"welcome_text",
			"welcome_button_title",
			"follow_text",
			"follow_button_title",
			"link_text",
			"link_buttons",
		];
		const errors = fields.map((field) => ({
			field,
			index: [
				"keywords",
				"exclude_keywords",
				"public_reply_variants",
				"link_buttons",
			].includes(field)
				? 0
				: null,
			part: field === "link_buttons" ? "title" : null,
			code: field === "exclude_keywords" ? "keyword_conflict" : "invalid",
			limit: null,
			unit: null,
		}));
		server((method) => {
			if (method === "POST") return json({ ...draft, answers, toggles }, 201);
			if (method === "PUT") return json({ errors }, 422);
		});
		render(<Automations accountId="acc" t={t} language={language} />);
		fireEvent.click(await screen.findByText(t.newAutomation));
		await screen.findByText(post.caption);
		fireEvent.click(screen.getByText(t.save));
		await screen.findByText(t.fix);
		expect(
			screen.getByLabelText(t.excludeKeywords).parentElement?.textContent,
		).toContain(t.errors.keyword_conflict);
		for (const label of [
			t.keywords,
			t.welcome,
			t.welcomeTitle,
			t.followText,
			t.followTitle,
			t.linkText,
		]) {
			expect(
				screen.getByLabelText(label).parentElement?.textContent,
				label,
			).toContain(t.errors.invalid);
		}
		for (const label of [t.buttonTitle, `${t.variant} 1`]) {
			expect(
				screen.getByLabelText(label).closest("label")?.parentElement
					?.textContent,
				label,
			).toContain(t.errors.invalid);
		}
		for (const label of [
			t.likeComment,
			t.publicReply,
			t.includeReplies,
			t.welcomeToggle,
		]) {
			expect(screen.getByText(label).textContent).toContain(t.errors.invalid);
		}
		expect(
			screen.getByLabelText(t.specificPost).closest(".choices")
				?.nextElementSibling?.textContent,
		).toBe(t.errors.invalid);
		expect(screen.getAllByText(t.errors.invalid)).toHaveLength(
			fields.length - 1,
		);
	},
);
