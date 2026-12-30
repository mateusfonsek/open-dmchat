import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
	cleanup,
	render,
	screen,
	fireEvent,
	waitFor,
	within,
} from "@testing-library/react";
import { App } from "./App";

beforeEach(() => history.replaceState(null, "", "/"));
afterEach(() => {
	cleanup();

	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});
function load(accounts: unknown, storage = new Map<string, string>()) {
	vi.stubGlobal("localStorage", {
		getItem: (key: string) => storage.get(key) ?? null,
		setItem: (key: string, value: string) => storage.set(key, value),
		removeItem: (key: string) => storage.delete(key),
	});
	const paused = (id: string, contact_id: string, paused_until: string) => ({
		id,
		contact_id,
		paused_until,
		kind: "tap",
		username: null,
		text: null,
		reason: "paused",
		received_at: "2030-01-01T10:00:00Z",
	});
	const fetch = vi.fn(async (url: string) => {
		if (url === "/api/accounts")
			return new Response(JSON.stringify(accounts), {
				status: accounts ? 200 : 401,
			});
		if (url.endsWith("/held-events"))
			return new Response(
				JSON.stringify({
					events: [
						paused("e1", "k1", "2999-01-01T00:00:00Z"),
						paused("e2", "k1", "2999-01-01T00:00:00Z"),
						paused("e3", "k2", "2999-01-01T00:00:00Z"),
						paused("e4", "k3", "2000-01-01T00:00:00Z"),
					],
					next_cursor: null,
				}),
			);
		return new Response("[]");
	});
	vi.stubGlobal("fetch", fetch);
	render(<App />);
	return fetch;
}
const first = {
	id: "1",
	username: "sample_one",
	picture: "https://example.com/1.jpg",
	disconnected: false,
};
const second = {
	...first,
	id: "2",
	username: "sample_two",
	disconnected: true,
};

it("defaults to English and offers Brazilian Portuguese", async () => {
	vi.spyOn(navigator, "language", "get").mockReturnValue("fr");
	load(null);
	await screen.findByText(/business portfolio/);
	expect(location.pathname).toBe("/login");
	expect(screen.getByRole("link").getAttribute("href")).toBe("/api/auth/start");
	const [portuguese, english] = [/Português/, /English/].map((name) =>
		screen.getByRole("button", { name }),
	);
	expect(english.getAttribute("aria-pressed")).toBe("true");
	fireEvent.click(portuguese);
	expect(portuguese.getAttribute("aria-pressed")).toBe("true");
	screen.getByText(/portfólio empresarial/);
	expect(localStorage.getItem("language")).toBe("pt-BR");
});

it("plays the keyword a visitor chooses", async () => {
	load(null);
	const demo = within(
		await screen.findByRole("region", { name: "How it works" }),
	);
	demo.getByText("Open the guide");
	fireEvent.click(demo.getByRole("button", { name: "recipe" }));
	demo.getByText("See the recipe");
	expect(demo.queryByText("Open the guide")).toBeNull();
	await waitFor(() =>
		expect(document.querySelector(".demo-comment.shown")).toBeTruthy(),
	);
});

it("says when sign-in did not finish", async () => {
	history.replaceState(null, "", "/?signin=failed");
	load(null);
	await screen.findByText("Sign-in didn’t finish. Please try again.");
	expect(location.search).toBe("");
});

it("uses the browser language and skips the picker for one Account", async () => {
	vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
	load([first]);
	await screen.findByRole("heading", { name: "Automações" });
	expect(location.pathname).toBe("/automations");
	screen.getByText("Sua Conta");
});

it("picks, switches, shows the reconnection banner and signs out", async () => {
	const fetch = load([first, second]);
	fireEvent.click(await screen.findByText("@sample_one"));
	expect(document.querySelector("img")?.getAttribute("src")).toBe(
		first.picture,
	);
	expect(screen.queryByRole("alert")).toBeNull();
	fireEvent.click(screen.getByLabelText("Account: @sample_one"));
	fireEvent.click(screen.getByRole("button", { name: "@sample_two" }));
	screen.getByText("Sign in again");
	expect(localStorage.getItem("account")).toBe("2");
	fireEvent.click(screen.getByText("Sign out"));
	await screen.findByText("Continue with Meta");
	expect(fetch).toHaveBeenCalledWith("/api/auth/logout", { method: "POST" });
	expect(localStorage.getItem("account")).toBeNull();
});

it("opens the address it was given, in the Account used last", async () => {
	history.replaceState(null, "", "/held");
	load([first, second], new Map([["account", "1"]]));
	await screen.findByRole("heading", { name: "Held events" });
	screen.getByLabelText("Account: @sample_one");
});

it("counts the contacts that are paused now", async () => {
	load([first]);
	const link = await screen.findByRole("link", { name: /Held events/ });
	await waitFor(() =>
		expect(link.textContent).toBe("Held events2 contacts paused now"),
	);
});

it("offers another sign-in after an empty grant", async () => {
	load([]);
	await screen.findByText("No Instagram accounts shared");
	screen.getByText("Sign in again");
});

it("replaces an expired picture with the Account initial", async () => {
	load([first]);
	await screen.findByLabelText("Account: @sample_one");
	for (const image of document.querySelectorAll("img")) fireEvent.error(image);
	expect(document.querySelector("img")).toBeNull();
	expect(screen.getAllByText("S").length).toBeGreaterThan(0);
});
