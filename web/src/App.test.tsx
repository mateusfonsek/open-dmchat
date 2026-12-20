import { afterEach, expect, it, vi } from "vitest";
import { cleanup, render, screen, fireEvent } from "@testing-library/react";
import { App } from "./App";

afterEach(() => {
	cleanup();

	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});
function load(data: unknown) {
	const storage = new Map<string, string>();
	vi.stubGlobal("localStorage", {
		getItem: (key: string) => storage.get(key),
		setItem: (key: string, value: string) => storage.set(key, value),
	});
	const fetch = vi
		.fn()
		.mockResolvedValue(
			new Response(JSON.stringify(data), { status: data ? 200 : 401 }),
		);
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
	expect(screen.getByRole("link").getAttribute("href")).toBe("/api/auth/start");
	fireEvent.change(screen.getByRole("combobox"), {
		target: { value: "pt-BR" },
	});
	screen.getByText(/portfólio empresarial/);
	expect(localStorage.getItem("language")).toBe("pt-BR");
});

it("uses the browser language and skips the picker for one Account", async () => {
	vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
	load([first]);
	await screen.findByText("Automações");
	expect(screen.queryByText("Trocar de Conta")).toBeNull();
});

it("picks, switches, shows the reconnection banner and signs out", async () => {
	const fetch = load([first, second]);
	fireEvent.click(await screen.findByText("@sample_one"));
	expect(document.querySelector("img")?.src).toBe(first.picture);
	expect(screen.queryByRole("alert")).toBeNull();
	fireEvent.click(screen.getByText("Switch Account"));
	fireEvent.click(screen.getByText("@sample_two"));
	screen.getByText("Sign in again");
	expect(screen.queryByText("@sample_one")).toBeNull();
	fireEvent.click(screen.getByText("Sign out"));
	await screen.findByText("Sign in to DMChat");
	expect(fetch).toHaveBeenCalledWith("/api/auth/logout", { method: "POST" });
});

it("offers another sign-in after an empty grant", async () => {
	load([]);
	await screen.findByText("No Instagram accounts shared");
	screen.getByText("Sign in again");
});

it("replaces an expired picture with the Account initial", async () => {
	load([first]);
	await screen.findByText("@sample_one");
	fireEvent.error(screen.getByRole("presentation"));
	expect(document.querySelector("img")).toBeNull();
	screen.getByText("S");
});
