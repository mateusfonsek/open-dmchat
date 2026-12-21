import { afterEach, expect, it, vi } from "vitest";
import {
	cleanup,
	fireEvent,
	render,
	screen,
	waitFor,
} from "@testing-library/react";
import { messages } from "./i18n";
import { parseSettings, Settings } from "./Settings";

afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
});

const defaults = {
	human_reply_pause_hours: 24,
	max_steps_per_run: 50,
	max_runs_per_contact_per_hour: 10,
};

function json(data: unknown, status = 200) {
	return new Response(JSON.stringify(data), { status });
}

it("validates whole numbers within each range", () => {
	expect(
		parseSettings({
			human_reply_pause_hours: "2",
			max_steps_per_run: " 20 ",
			max_runs_per_contact_per_hour: "1000",
		}),
	).toEqual({
		settings: {
			human_reply_pause_hours: 2,
			max_steps_per_run: 20,
			max_runs_per_contact_per_hour: 1000,
		},
	});
	expect(
		parseSettings({
			human_reply_pause_hours: "0",
			max_steps_per_run: "1.5",
			max_runs_per_contact_per_hour: "",
		}),
	).toEqual({
		errors: [
			{ field: "human_reply_pause_hours", min: 1, max: 720 },
			{ field: "max_steps_per_run", min: 1, max: 1000 },
			{ field: "max_runs_per_contact_per_hour", min: 1, max: 1000 },
		],
	});
});

it("loads, edits and saves the pause duration", async () => {
	const fetch = vi
		.fn()
		.mockResolvedValueOnce(json(defaults))
		.mockResolvedValueOnce(json({ ...defaults, human_reply_pause_hours: 2 }));
	vi.stubGlobal("fetch", fetch);
	render(<Settings accountId="acc" t={messages.en} />);
	const pause = await screen.findByLabelText("Pause automations for (hours)");
	expect((pause as HTMLInputElement).value).toBe("24");
	fireEvent.change(pause, { target: { value: "2" } });
	fireEvent.click(screen.getByText("Save settings"));
	await screen.findByText("Settings saved.");
	expect(fetch).toHaveBeenLastCalledWith("/api/accounts/acc/settings", {
		method: "PUT",
		headers: { "content-type": "application/json" },
		body: JSON.stringify({ ...defaults, human_reply_pause_hours: 2 }),
	});
});

it("shows range errors without saving, in Brazilian Portuguese", async () => {
	const fetch = vi.fn().mockResolvedValueOnce(json(defaults));
	vi.stubGlobal("fetch", fetch);
	render(<Settings accountId="acc" t={messages["pt-BR"]} />);
	const steps = await screen.findByLabelText("Passos por execução, no máximo");
	fireEvent.change(steps, { target: { value: "5000" } });
	fireEvent.click(screen.getByText("Salvar configurações"));
	await screen.findByText("Informe um número inteiro de 1 a 1000.");
	expect(steps.getAttribute("aria-invalid")).toBe("true");
	await waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
});
