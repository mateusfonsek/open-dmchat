import { type FormEvent, type ReactNode, useId, useState } from "react";
import { Eye, EyeOff } from "lucide-react";
import type { EnterAccessKey } from "./generated/EnterAccessKey";
import type { Texts } from "./i18n";

/** How long the mark celebrates before the screen gives way. */
const HOP = 350;

/** The mark, awake: it looks away while there is a key in the field. */
function Mark({ mood }: { mood: string }) {
	return (
		<svg aria-hidden="true" className={`key-mark ${mood}`} viewBox="6 5 50 57">
			<path
				d="M8 13a7 7 0 0 1 7-7h17a22.5 22.5 0 0 1 0 45h-3.5l-9.7 8.9a2.2 2.2 0 0 1-3.7-1.6V51H15a7 7 0 0 1-7-7z"
				fill="currentColor"
			/>
			<ellipse cx="28" cy="27.5" rx="3.75" ry="6.5" />
			<ellipse cx="42" cy="27.5" rx="3.75" ry="6.5" />
		</svg>
	);
}

/**
 * Asks for the installation's access key, before anything else. It only opens
 * the door: the API is what refuses a browser that has not entered the key.
 */
export function AccessKey({
	t,
	language,
	onOpen,
}: {
	t: Texts;
	/** The language control. */
	language: ReactNode;
	onOpen: () => void;
}) {
	const a = t.access;
	const id = useId();
	const [key, setKey] = useState("");
	const [shown, setShown] = useState(false);
	const [state, setState] = useState<"idle" | "busy" | "wrong" | "failed" | "ok">(
		"idle",
	);
	const error =
		state === "wrong" ? a.wrong : state === "failed" ? t.failed : undefined;

	async function submit(event: FormEvent) {
		event.preventDefault();
		if (state === "busy" || state === "ok") return;
		setState("busy");
		try {
			const body: EnterAccessKey = { key };
			const res = await fetch("/api/access", {
				method: "POST",
				headers: { "Content-Type": "application/json" },
				body: JSON.stringify(body),
			});
			// 404: the installation no longer asks for a key.
			if (res.ok || res.status === 404) {
				setState("ok");
				setTimeout(onOpen, HOP);
			} else setState(res.status === 401 ? "wrong" : "failed");
		} catch {
			setState("failed");
		}
	}

	const mood =
		state === "wrong" || state === "ok"
			? state
			: key
				? shown
					? "shut peek"
					: "shut"
				: "";
	return (
		<div className="outside">
			<header className="key-header">{language}</header>
			<main>
				<form className="key-form" onSubmit={submit}>
					<Mark mood={mood} />
					<h1>{a.title}</h1>
					<p id={`${id}-intro`}>{a.intro}</p>
					<label htmlFor={id}>{a.label}</label>
					<div className="key-field">
						<input
							aria-describedby={error ? `${id}-error` : `${id}-intro`}
							aria-invalid={state === "wrong"}
							autoCapitalize="none"
							autoComplete="current-password"
							// biome-ignore lint/a11y/noAutofocus: the screen's only field
							autoFocus
							className="input"
							id={id}
							name="access-key"
							onChange={(event) => {
								setKey(event.target.value);
								setState("idle");
							}}
							required
							spellCheck={false}
							type={shown ? "text" : "password"}
							value={key}
						/>
						<button
							aria-label={shown ? a.hide : a.show}
							className="icon-btn"
							onClick={() => setShown(!shown)}
							type="button"
						>
							{shown ? <EyeOff aria-hidden="true" /> : <Eye aria-hidden="true" />}
						</button>
					</div>
					{error && (
						<small className="error" id={`${id}-error`} role="alert">
							{error}
						</small>
					)}
					<button className="btn primary large" type="submit">
						{a.enter}
					</button>
					<small>
						{a.help} <code>ACCESS_KEY</code>.
					</small>
				</form>
			</main>
		</div>
	);
}
