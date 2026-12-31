import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
	cleanup,
	fireEvent,
	render,
	screen,
	waitFor,
} from "@testing-library/react";
import { App } from "./App";

const KEY = "synthetic-access-key-0123456789abcdef";
const account = {
	id: "1",
	username: "sample_one",
	picture: null,
	disconnected: false,
};

beforeEach(() => history.replaceState(null, "", "/"));
afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});

/** A server behind an access key, and what the browser stored. */
function load({ open = false, broken = false } = {}) {
	const storage = new Map<string, string>();
	vi.stubGlobal("localStorage", {
		getItem: (key: string) => storage.get(key) ?? null,
		setItem: (key: string, value: string) => storage.set(key, value),
		removeItem: (key: string) => storage.delete(key),
	});
	const server = { open, broken };
	const fetch = vi.fn(async (url: string, init?: RequestInit) => {
		if (url === "/api/access") {
			if (server.broken) return new Response(null, { status: 500 });
			server.open = JSON.parse(String(init?.body)).key === KEY;
			return new Response(null, { status: server.open ? 204 : 401 });
		}
		if (url === "/api/auth/logout") {
			server.open = false;
			return new Response(null, { status: 204 });
		}
		if (!server.open)
			return new Response(JSON.stringify({ code: "access_key_required" }), {
				status: 401,
			});
		if (url === "/api/accounts")
			return new Response(JSON.stringify([account]));
		if (url.includes("/held-events"))
			return new Response(
				JSON.stringify({ events: [], next_cursor: null, paused_contacts: 0 }),
			);
		return new Response("[]");
	});
	vi.stubGlobal("fetch", fetch);
	render(<App />);
	return { fetch, server, storage };
}
async function enter(key: string) {
	fireEvent.change(await screen.findByLabelText("Access key"), {
		target: { value: key },
	});
	fireEvent.click(screen.getByRole("button", { name: "Continue" }));
}

it("asks for the key before showing anything else", async () => {
	load();
	const field = await screen.findByLabelText("Access key");
	expect(field.getAttribute("type")).toBe("password");
	expect(document.activeElement).toBe(field);
	expect(screen.queryByText("Continue with Meta")).toBeNull();
	fireEvent.click(screen.getByRole("button", { name: "Show key" }));
	expect(field.getAttribute("type")).toBe("text");
	fireEvent.click(screen.getByRole("button", { name: /Português/ }));
	screen.getByText("Este DMChat é privado.");
});

it("opens the address it was given, and keeps the key nowhere", async () => {
	history.replaceState(null, "", "/held");
	const { storage } = load();
	await enter(KEY);
	await screen.findByRole("heading", { name: "Held events" });
	expect(JSON.stringify([...storage])).not.toContain(KEY);
	expect(location.href).not.toContain(KEY);
});

it("says when the key is wrong, until it is changed", async () => {
	load();
	await enter("wrong");
	const field = screen.getByLabelText("Access key");
	await screen.findByText("Wrong key. Check it and try again.");
	expect(field.getAttribute("aria-invalid")).toBe("true");
	fireEvent.change(field, { target: { value: "other" } });
	expect(screen.queryByRole("alert")).toBeNull();
});

it("does not blame the key when the server fails", async () => {
	load({ broken: true });
	await enter(KEY);
	await screen.findByText("Couldn’t reach DMChat. Please try again.");
});

it("asks for the key again after signing out", async () => {
	load({ open: true });
	fireEvent.click(await screen.findByText("Sign out"));
	await screen.findByLabelText("Access key");
	expect(screen.queryByText("@sample_one")).toBeNull();
});

it("covers what was open once the key expires", async () => {
	const { server } = load({ open: true });
	await screen.findByRole("heading", { name: "Automations" });
	server.open = false;
	fireEvent.focus(window);
	await screen.findByLabelText("Access key");
	await waitFor(() => expect(screen.queryByText("@sample_one")).toBeNull());
});
