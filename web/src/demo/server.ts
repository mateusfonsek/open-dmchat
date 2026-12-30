import type { Automation } from "../generated/Automation";
import type { HeldEvent } from "../generated/HeldEvent";
import { initialLanguage, type Language } from "../i18n";
import * as data from "./data";

/**
 * The demo's API: answers the app's requests in the browser, from made-up
 * data that lives until the page is reloaded. Nothing leaves the page.
 */
export function installDemo() {
	// Opens straight in the Account that has something to show.
	if (!localStorage.getItem("account"))
		localStorage.setItem("account", data.accounts[0].id);
	let signedIn = true;
	let settings: unknown = {
		human_reply_pause_hours: 24,
		max_steps_per_run: 50,
		max_runs_per_contact_per_hour: 10,
	};
	// The sample texts follow the interface's language.
	const samples = new Map<
		Language,
		{ automations: Automation[]; held: HeldEvent[] }
	>();
	const sample = () => {
		const language = initialLanguage();
		const known = samples.get(language);
		if (known) return known;
		const created = {
			automations: data.automations(language),
			held: data.heldEvents(language),
		};
		samples.set(language, created);
		return created;
	};
	const json = (body: unknown, status = 200) =>
		new Response(JSON.stringify(body), { status });
	const done = () => new Response(null, { status: 204 });

	function answer(method: string, url: URL, body: Record<string, unknown>) {
		const path = url.pathname.slice(url.pathname.indexOf("/api/") + 4);
		if (path === "/auth/logout") {
			signedIn = false;
			return done();
		}
		if (!signedIn) return json({}, 401);
		if (path === "/accounts") return json(data.accounts);
		const [, , account, resource, id, action, run] = path.split("/");
		const state = sample();
		// The second Account shows how each one keeps its own data.
		const empty = account !== data.accounts[0].id;
		if (resource === "media") return json(data.media(initialLanguage()));
		if (resource === "settings") {
			if (method === "PUT") settings = body;
			return json(settings);
		}
		if (resource === "contacts") {
			state.held = state.held.map((e) =>
				e.contact_id === id ? { ...e, paused_until: null } : e,
			);
			return done();
		}
		if (resource === "held-events") {
			if (method === "DELETE") {
				state.held = state.held.filter((e) => e.paused_until);
				return done();
			}
			const events = empty ? [] : state.held;
			const paused = events.filter((e) => e.paused_until);
			return json({
				events: url.searchParams.has("paused") ? paused : events,
				next_cursor: null,
				paused_contacts: new Set(paused.map((e) => e.contact_id)).size,
			});
		}
		if (resource !== "automations") return json({}, 404);
		if (!id) {
			if (method === "GET") return json(empty ? [] : state.automations);
			const created: Automation = {
				...data.automations(initialLanguage())[2],
				id: crypto.randomUUID(),
				name: null,
				draft_saved: false,
				revision: 0,
				toggles: {
					like_comment: false,
					public_reply: false,
					welcome_message: false,
					ask_to_follow: false,
				},
				created_at: new Date().toISOString(),
			};
			created.answers = {
				...created.answers,
				link_text:
					initialLanguage() === "en"
						? "Here’s the link you asked for."
						: "Aqui está o link que você pediu.",
				media_id: null,
				keywords: [],
				link_buttons: [
					{
						title: initialLanguage() === "en" ? "Open link" : "Abrir link",
						url: "",
					},
				],
			};
			state.automations = [created, ...state.automations];
			return json(created, 201);
		}
		const found = state.automations.find((a) => a.id === id);
		if (!found) return json({}, 404);
		if (action === "runs") {
			const all = data.runs(found);
			if (!run) return json({ runs: all.map(summary), next_cursor: null });
			const detail = all.find((r) => r.id === run);
			return detail ? json(detail) : json({}, 404);
		}
		if (method === "DELETE") {
			state.automations = state.automations.filter((a) => a.id !== id);
			return done();
		}
		const change = (patch: Partial<Automation>) => {
			const changed = { ...found, ...patch };
			state.automations = state.automations.map((a) =>
				a.id === id ? changed : a,
			);
			return json(changed);
		};
		if (method === "PATCH")
			return change({ name: String(body.name).trim() || null });
		if (method === "PUT")
			return change({
				toggles: body.toggles as Automation["toggles"],
				answers: body.answers as Automation["answers"],
				draft_saved: true,
				revision: found.revision + 1,
				has_unpublished_changes: true,
			});
		if (action === "deactivate") return change({ status: "inactive" });
		if (action === "reactivate") return change({ status: "active" });
		if (action === "activate")
			return change({
				status: "active",
				live_version: (found.live_version ?? 0) + 1,
				has_unpublished_changes: false,
				live_post_scope: found.answers
					.post_scope as Automation["live_post_scope"],
				live_media_id: found.answers.media_id as string | null,
			});
		return json(found);
	}

	// Says so on the page, except while recording it (`VITE_DEMO=clean`).
	if (import.meta.env.VITE_DEMO !== "clean") {
		const note = document.createElement("p");
		note.className = "demo-note";
		const label = document.createElement("strong");
		label.textContent = "Demo";
		const detail = document.createElement("span");
		detail.textContent =
			initialLanguage() === "en"
				? " with made-up data"
				: " com dados fictícios";
		note.append(label, detail);
		document.body.append(note);
	}

	const network = window.fetch.bind(window);
	window.fetch = async (input, init) => {
		const url = new URL(String(input), location.href);
		if (!url.pathname.includes("/api/")) return network(input, init);
		await new Promise((resolve) => setTimeout(resolve, 120));
		return answer(
			init?.method ?? "GET",
			url,
			init?.body ? JSON.parse(String(init.body)) : {},
		);
	};
	// Signing in would leave for Meta: the demo just comes back.
	document.addEventListener(
		"click",
		(event) => {
			const link = (event.target as Element).closest?.("a");
			if (!link?.getAttribute("href")?.startsWith("/api/auth/start")) return;
			event.preventDefault();
			signedIn = true;
			window.dispatchEvent(new Event("focus"));
		},
		true,
	);
}

/** A run without what only its own screen shows. */
function summary({
	steps: _steps,
	messages,
	comment_text: _comment,
	flow_version: _version,
	...run
}: ReturnType<typeof data.runs>[0]) {
	return {
		...run,
		failed_messages: messages.filter((m) => m.status === "failed").length,
		unknown_messages: 0,
	};
}
