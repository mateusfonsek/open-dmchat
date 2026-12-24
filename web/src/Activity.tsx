import { useCallback, useEffect, useState } from "react";
import { ArrowLeft, ChevronRight, History } from "lucide-react";
import type { RunDetail } from "./generated/RunDetail";
import type { RunPage } from "./generated/RunPage";
import type { RunSummary } from "./generated/RunSummary";
import type { Language, Texts } from "./i18n";
import { reasonText } from "./reasons";

type Props = {
	accountId: string;
	automationId: string;
	t: Texts;
	language: Language;
	/** Where the back button leads. */
	backLabel: string;
	onBack: () => void;
};

export function formatTime(timestamp: string, language: Language) {
	const date = new Date(timestamp);
	return Number.isNaN(date.getTime())
		? ""
		: date.toLocaleString(language, {
				dateStyle: "medium",
				timeStyle: "short",
			});
}

export const fill = (text: string, values: Record<string, string | number>) =>
	text.replace(/\{(\w+)\}/g, (_, key) => String(values[key] ?? ""));

/** Why a run was cancelled or failed, readable. */
function runReason(
	run: Pick<RunSummary, "cancel_reason" | "error">,
	language: Language,
) {
	const reason = run.cancel_reason ?? run.error;
	return reason ? reasonText(reason, language) : undefined;
}

/** An automation's Activity: its runs, newest first, and each run's detail. */
export function Activity({
	accountId,
	automationId,
	t,
	language,
	backLabel,
	onBack,
}: Props) {
	const base = `/api/accounts/${accountId}/automations/${automationId}/runs`;
	const [runs, setRuns] = useState<RunSummary[]>();
	const [next, setNext] = useState<string | null>(null);
	const [failed, setFailed] = useState(false);
	const [busy, setBusy] = useState(false);
	const [open, setOpen] = useState<string>();
	const load = useCallback(
		async (cursor: string | null) => {
			setBusy(true);
			try {
				const query = cursor ? `?cursor=${encodeURIComponent(cursor)}` : "";
				const res = await fetch(base + query);
				if (!res.ok) throw Error();
				const page: RunPage = await res.json();
				setRuns((items) =>
					cursor ? [...(items ?? []), ...page.runs] : page.runs,
				);
				setNext(page.next_cursor);
				setFailed(false);
			} catch {
				setFailed(true);
			} finally {
				setBusy(false);
			}
		},
		[base],
	);
	useEffect(() => {
		load(null);
	}, [load]);
	const a = t.activity;
	if (open)
		return (
			<Run
				uri={`${base}/${open}`}
				t={t}
				language={language}
				onBack={() => setOpen(undefined)}
			/>
		);
	return (
		<div className="activity">
			<button className="back" type="button" onClick={onBack}>
				<ArrowLeft size={17} />
				{backLabel}
			</button>
			<div className="heading">
				<h1>
					{a.title} · {t.templateName}
				</h1>
			</div>
			{failed && <p role="alert">{t.failed}</p>}
			{runs === undefined ? (
				!failed && <p role="status">{t.loading}</p>
			) : runs.length === 0 ? (
				<div className="empty">
					<History size={36} />
					{a.none}
				</div>
			) : (
				<>
					<ul className="runs">
						{runs.map((run) => {
							const reason = runReason(run, language);
							return (
								<li key={run.id}>
									<button
										className="row"
										type="button"
										onClick={() => setOpen(run.id)}
									>
										<strong>
											{run.username ? `@${run.username}` : a.unknownContact}
										</strong>
										<time dateTime={run.started_at}>
											{formatTime(run.started_at, language)}
										</time>
										<span className={`badge ${run.outcome}`}>
											{a.outcomes[run.outcome]}
										</span>
										{run.started_by === "tap" && (
											<span className="origin">{a.origins.tap}</span>
										)}
										{run.failed_messages > 0 && (
											<span className="badge failed">
												{fill(a.failedMessages, {
													count: run.failed_messages,
												})}
											</span>
										)}
										{run.unknown_messages > 0 && (
											<span className="badge unknown">
												{fill(a.unknownMessages, {
													count: run.unknown_messages,
												})}
											</span>
										)}
										{reason && <small className="reason">{reason}</small>}
										<ChevronRight size={18} />
									</button>
								</li>
							);
						})}
					</ul>
					{next && (
						<button type="button" disabled={busy} onClick={() => load(next)}>
							{a.more}
						</button>
					)}
				</>
			)}
		</div>
	);
}

function Run({
	uri,
	t,
	language,
	onBack,
}: {
	uri: string;
	t: Texts;
	language: Language;
	onBack: () => void;
}) {
	const [run, setRun] = useState<RunDetail | null>();
	useEffect(() => {
		let current = true;
		fetch(uri)
			.then((res) => (res.ok ? res.json() : Promise.reject()))
			.then((data: RunDetail) => current && setRun(data))
			.catch(() => current && setRun(null));
		return () => {
			current = false;
		};
	}, [uri]);
	const a = t.activity;
	const reason = run && runReason(run, language);
	return (
		<div className="activity">
			<button className="back" type="button" onClick={onBack}>
				<ArrowLeft size={17} />
				{a.backToRuns}
			</button>
			{run === undefined ? (
				<p role="status">{t.loading}</p>
			) : run === null ? (
				<p role="alert">{t.failed}</p>
			) : (
				<>
					<div className="heading">
						<h1>{run.username ? `@${run.username}` : a.unknownContact}</h1>
						<span className={`badge ${run.outcome}`}>
							{a.outcomes[run.outcome]}
						</span>
					</div>
					<dl className="facts">
						<dt>{a.startedAt}</dt>
						<dd>
							<time dateTime={run.started_at}>
								{formatTime(run.started_at, language)}
							</time>{" "}
							· {fill(a.version, { number: run.flow_version })}
						</dd>
						<dt>{a.startedBy}</dt>
						<dd>{a.origins[run.started_by]}</dd>
						{run.comment_text !== null && (
							<>
								<dt>{a.comment}</dt>
								<dd>“{run.comment_text}”</dd>
							</>
						)}
						{reason && (
							<>
								<dt>{a.reason}</dt>
								<dd className="reason">{reason}</dd>
							</>
						)}
					</dl>
					<h2>{a.steps}</h2>
					{run.steps.length ? (
						<ol className="steps">
							{run.steps.map((step, index) => (
								// Steps can repeat a node; their position is their identity.
								// biome-ignore lint/suspicious/noArrayIndexKey: append-only log
								<li key={index}>
									{a.stepTypes[step.node_type] ?? step.node_type}
									<time dateTime={step.executed_at}>
										{formatTime(step.executed_at, language)}
									</time>
								</li>
							))}
						</ol>
					) : (
						<p>{a.noSteps}</p>
					)}
					<h2>{a.messages}</h2>
					{run.messages.length ? (
						<ul className="messages">
							{run.messages.map((message) => (
								<li key={message.id}>
									<div className="row">
										<strong>{a.kinds[message.kind] ?? message.kind}</strong>
										<span className={`badge ${message.status}`}>
											{a.messageStatus[message.status]}
										</span>
									</div>
									{message.text && <p>{message.text}</p>}
									{(message.status === "failed" ||
										message.status === "unknown") && (
										<small className="reason">
											{message.error_reason
												? reasonText(message.error_reason, language)
												: ""}
											{message.error_code !== null &&
												` (${fill(a.errorCode, {
													code:
														message.error_subcode !== null
															? `${message.error_code}/${message.error_subcode}`
															: message.error_code,
												})})`}
										</small>
									)}
								</li>
							))}
						</ul>
					) : (
						<p>{a.noMessages}</p>
					)}
				</>
			)}
		</div>
	);
}
