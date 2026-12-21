import { useEffect, useState } from "react";
import type { AccountSettings } from "./generated/AccountSettings";
import type { SettingError } from "./generated/SettingError";
import type { SettingErrors } from "./generated/SettingErrors";
import type { Texts } from "./i18n";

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
	const [notice, setNotice] = useState<string>();
	const [failed, setFailed] = useState(false);
	const [busy, setBusy] = useState(false);
	useEffect(() => {
		let current = true;
		fetch(uri)
			.then((res) => (res.ok ? res.json() : Promise.reject()))
			.then((data: AccountSettings) => current && setForm(toForm(data)))
			.catch(() => current && setFailed(true));
		return () => {
			current = false;
		};
	}, [uri]);

	async function save() {
		if (!form) return;
		setNotice(undefined);
		const parsed = parseSettings(form);
		if ("errors" in parsed) {
			setErrors(parsed.errors);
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
				setErrors(((await res.json()) as SettingErrors).errors);
				return;
			}
			if (!res.ok) throw Error();
			setForm(toForm(await res.json()));
			setErrors([]);
			setNotice(t.settingsSaved);
		} catch {
			setNotice(t.failed);
		} finally {
			setBusy(false);
		}
	}

	if (failed) return <p role="alert">{t.failed}</p>;
	if (!form) return <p role="status">{t.loading}</p>;
	const input = (field: Field, label: string) => {
		const error = errors.find((e) => e.field === field);
		const [min, max] = RANGES[field];
		return (
			<div className="field">
				<label className="stack" htmlFor={field}>
					{label}
				</label>
				<input
					id={field}
					type="number"
					inputMode="numeric"
					min={min}
					max={max}
					step={1}
					aria-invalid={Boolean(error)}
					value={form[field]}
					onChange={(e) => setForm({ ...form, [field]: e.target.value })}
				/>
				{error && (
					<small className="error">
						{t.outOfRange
							.replace("{min}", String(error.min))
							.replace("{max}", String(error.max))}
					</small>
				)}
			</div>
		);
	};
	return (
		<form
			className="editor"
			noValidate
			onSubmit={(e) => {
				e.preventDefault();
				save();
			}}
		>
			<div className="heading">
				<h1>{t.settingsTitle}</h1>
			</div>
			<fieldset disabled={busy}>
				<legend>{t.pauseTitle}</legend>
				<p className="hint">{t.pauseHint}</p>
				{input("human_reply_pause_hours", t.pauseHours)}
			</fieldset>
			<fieldset disabled={busy}>
				<legend>{t.guardsTitle}</legend>
				<p className="hint">{t.guardsHint}</p>
				{input("max_steps_per_run", t.maxSteps)}
				{input("max_runs_per_contact_per_hour", t.maxRuns)}
			</fieldset>
			<div className="actions">
				{notice && <p role="status">{notice}</p>}
				<button className="primary" type="submit" disabled={busy}>
					{t.saveSettings}
				</button>
			</div>
		</form>
	);
}
