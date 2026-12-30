import { useCallback, useEffect, useRef, useState } from "react";
import type { AccountSettings } from "./generated/AccountSettings";
import type { SettingError } from "./generated/SettingError";
import type { SettingErrors } from "./generated/SettingErrors";
import type { Texts } from "./i18n";
import { LoadError, type Notice, Skeleton, Toast } from "./ui";

type Props = { accountId: string; t: Texts };
type Field = keyof AccountSettings;
type Form = Record<Field, string>;

/** Allowed ranges, mirrored from the API (it validates them too). */
export const RANGES: Record<Field, [number, number]> = {
	human_reply_pause_hours: [1, 720],
	max_steps_per_run: [1, 1000],
	max_runs_per_contact_per_hour: [1, 1000],
};

/** Parses the form, or lists the fields out of range. */
export function parseSettings(
	form: Form,
): { settings: AccountSettings } | { errors: SettingError[] } {
	const errors: SettingError[] = [];
	const settings = {} as AccountSettings;
	for (const field of Object.keys(RANGES) as Field[]) {
		const [min, max] = RANGES[field];
		const value = Number(form[field].trim());
		if (
			form[field].trim() === "" ||
			!Number.isInteger(value) ||
			value < min ||
			value > max
		) {
			errors.push({ field, min, max });
		} else {
			settings[field] = value;
		}
	}
	return errors.length ? { errors } : { settings };
}

function toForm(settings: AccountSettings): Form {
	return {
		human_reply_pause_hours: String(settings.human_reply_pause_hours),
		max_steps_per_run: String(settings.max_steps_per_run),
		max_runs_per_contact_per_hour: String(
			settings.max_runs_per_contact_per_hour,
		),
	};
}

/** The Account's settings: the human reply pause and the loop guards. */
export function Settings({ accountId, t }: Props) {
	const uri = `/api/accounts/${accountId}/settings`;
	const [form, setForm] = useState<Form>();
	const [errors, setErrors] = useState<SettingError[]>([]);
	const [notice, setNotice] = useState<Notice>();
	const [failed, setFailed] = useState(false);
	const [busy, setBusy] = useState(false);
	const element = useRef<HTMLFormElement>(null);
	const mounted = useRef(true);
	const load = useCallback(() => {
		setFailed(false);
		fetch(uri)
			.then((res) => (res.ok ? res.json() : Promise.reject()))
			.then((data: AccountSettings) => mounted.current && setForm(toForm(data)))
			.catch(() => mounted.current && setFailed(true));
	}, [uri]);
	useEffect(() => {
		mounted.current = true;
		load();
		return () => {
			mounted.current = false;
		};
	}, [load]);

	function report(found: SettingError[]) {
		setErrors(found);
		element.current?.querySelector<HTMLElement>(`#${found[0]?.field}`)?.focus();
	}
	async function save() {
		if (!form) return;
		setNotice(undefined);
		const parsed = parseSettings(form);
		if ("errors" in parsed) {
			report(parsed.errors);
			return;
		}
		setBusy(true);
		try {
			const res = await fetch(uri, {
				method: "PUT",
				headers: { "content-type": "application/json" },
				body: JSON.stringify(parsed.settings),
			});
			if (res.status === 422) {
				report(((await res.json()) as SettingErrors).errors);
				return;
			}
			if (!res.ok) throw Error();
			setForm(toForm(await res.json()));
			setErrors([]);
			setNotice({ text: t.settingsSaved });
		} catch {
			setNotice({ text: t.failed, bad: true });
		} finally {
			setBusy(false);
		}
	}

	if (!form)
		return (
			<div className="page narrow">
				<h1>{t.settingsTitle}</h1>
				{failed ? (
					<LoadError onRetry={load} t={t} />
				) : (
					<Skeleton rows={3} t={t} />
				)}
			</div>
		);
	const input = (
		field: Field,
		{ label, unit, effect }: { label: string; unit: string; effect: string },
	) => {
		const error = errors.find((e) => e.field === field);
		const [min, max] = RANGES[field];
		return (
			<div className="setting">
				<div>
					<label htmlFor={field}>{label}</label>
					<p className="hint" id={`${field}-hint`}>
						{effect}
					</p>
				</div>
				<div className="field">
					<div className="with-unit">
						<input
							aria-describedby={`${field}-unit ${field}-hint`}
							aria-invalid={Boolean(error)}
							className="input"
							id={field}
							inputMode="numeric"
							max={max}
							min={min}
							onChange={(event) => {
								setForm({ ...form, [field]: event.target.value });
								setErrors(errors.filter((e) => e.field !== field));
							}}
							step={1}
							type="number"
							value={form[field]}
						/>
						<span id={`${field}-unit`}>{unit}</span>
					</div>
					{error && (
						<small className="error">
							{t.outOfRange
								.replace("{min}", String(error.min))
								.replace("{max}", String(error.max))}
						</small>
					)}
				</div>
			</div>
		);
	};
	return (
		<form
			className="page narrow"
			noValidate
			onSubmit={(event) => {
				event.preventDefault();
				save();
			}}
			ref={element}
		>
			<div className="page-head">
				<h1>{t.settingsTitle}</h1>
			</div>
			<fieldset className="settings" disabled={busy}>
				<legend>{t.pauseTitle}</legend>
				{input("human_reply_pause_hours", t.pause)}
			</fieldset>
			<fieldset className="settings" disabled={busy}>
				<legend>{t.guardsTitle}</legend>
				<p className="hint">{t.guardsHint}</p>
				{input("max_steps_per_run", t.maxSteps)}
				{input("max_runs_per_contact_per_hour", t.maxRuns)}
			</fieldset>
			<button className="btn primary" disabled={busy} type="submit">
				{t.saveSettings}
			</button>
			<Toast notice={notice} onClose={() => setNotice(undefined)} t={t} />
		</form>
	);
}
