import { useCallback, useEffect, useState } from "react";
import {
	ArrowLeft,
	ChevronRight,
	Heart,
	MessageCircle,
	MessageSquareReply,
	MousePointerClick,
	Send,
	Split,
	Workflow,
} from "lucide-react";
import { Trigger, titleOf } from "./automation";
import type { Automation } from "./generated/Automation";
import type { MediaItem } from "./generated/MediaItem";
import type { RunDetail } from "./generated/RunDetail";
import type { RunPage } from "./generated/RunPage";
import type { RunSummary } from "./generated/RunSummary";
import type { SentMessage } from "./generated/SentMessage";
import type { StepExecution } from "./generated/StepExecution";
import type { Language, Texts } from "./i18n";
import { reasonText } from "./reasons";
import { Link, paths } from "./router";
import { Badge, LoadError, Skeleton } from "./ui";

type Props = {
	accountId: string;
	automation: Automation;
	posts?: MediaItem[] | null;
	/** The run to show; without one, the list. */
	runId?: string;
	t: Texts;
	language: Language;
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
	automation,
	posts,
	runId,
	t,
	language,
}: Props) {
	const base = `/api/accounts/${accountId}/automations/${automation.id}/runs`;
	const [runs, setRuns] = useState<RunSummary[]>();
	const [next, setNext] = useState<string | null>(null);
	const [failed, setFailed] = useState(false);
	const [busy, setBusy] = useState(false);
	const load = useCallback(
		async (cursor: string | null) => {
			setBusy(true);
			setFailed(false);
			try {
				const query = cursor ? `?cursor=${encodeURIComponent(cursor)}` : "";
				const res = await fetch(base + query);
				if (!res.ok) throw Error();
				const page: RunPage = await res.json();
				setRuns((items) =>
					cursor ? [...(items ?? []), ...page.runs] : page.runs,
				);
				setNext(page.next_cursor);
			} catch {
				setFailed(true);
			} finally {
				setBusy(false);
			}
		},
		[base],
	);
	// Opening a run directly does not need the list yet.
	const wanted = !runId && !runs;
	useEffect(() => {
		if (wanted) load(null);
	}, [wanted, load]);
	const a = t.activity;
	if (runId)
		return (
			<Run
				back={paths.activity(automation.id)}
				key={runId}
				language={language}
				t={t}
				uri={`${base}/${runId}`}
			/>
		);
	return (
		<div className="page narrow">
			<Link className="back" to={paths.automation(automation.id)}>
				<ArrowLeft aria-hidden="true" />
				{titleOf(automation, t)}
			</Link>
			<div className="page-head">
				<div>
					<h1>{a.title}</h1>
					<p className="sentence">
						<Trigger automation={automation} posts={posts} t={t} />
					</p>
				</div>
			</div>
			{runs === undefined ? (
				!failed && <Skeleton t={t} />
			) : runs.length === 0 ? (
				<div className="empty">
					<p>{a.none}</p>
				</div>
			) : (
				<>
					<ul className="rows">
						{runs.map((run) => {
							const reason = runReason(run, language);
							return (
								<li key={run.id}>
									<Link to={paths.activity(automation.id, run.id)}>
										<span className="row-main">
											<strong>
												{run.username ? `@${run.username}` : a.unknownContact}
											</strong>
											<time dateTime={run.started_at}>
												{formatTime(run.started_at, language)}
											</time>
											{run.started_by === "tap" && (
												<small>{a.origins.tap}</small>
											)}
											{reason && <small>{reason}</small>}
										</span>
										<span className="badges">
											{run.failed_messages > 0 && (
												<Badge state="failed">
													{fill(a.failedMessages, {
														count: run.failed_messages,
													})}
												</Badge>
											)}
											{run.unknown_messages > 0 && (
												<Badge state="unknown">
													{fill(a.unknownMessages, {
														count: run.unknown_messages,
													})}
												</Badge>
											)}
											<Badge state={run.outcome}>
												{a.outcomes[run.outcome]}
											</Badge>
										</span>
										<ChevronRight aria-hidden="true" />
									</Link>
								</li>
							);
						})}
					</ul>
					{next && !failed && (
						<button
							className="btn more"
							disabled={busy}
							onClick={() => load(next)}
							type="button"
						>
							{a.more}
						</button>
					)}
				</>
			)}
			{failed && <LoadError onRetry={() => load(runs ? next : null)} t={t} />}
		</div>
	);
}

/**
 * The steps of a run, each with the messages it queued. A step may run more
 * than once: its messages are dealt in order, one per visit, and the last
 * visit takes the rest. Messages of no known step come after.
 */
export function timeline(run: Pick<RunDetail, "steps" | "messages">): {
	entries: { step: StepExecution; messages: SentMessage[] }[];
	rest: SentMessage[];
} {
	const pending = new Map<string | null, SentMessage[]>();
	for (const message of run.messages)
		pending.set(message.node_id, [
			...(pending.get(message.node_id) ?? []),
			message,
		]);
	const visits = new Map<string, number>();
	for (const step of run.steps)
		visits.set(step.node_id, (visits.get(step.node_id) ?? 0) + 1);
	const entries = run.steps.map((step) => {
		const queue = pending.get(step.node_id) ?? [];
		const left = (visits.get(step.node_id) ?? 1) - 1;
		visits.set(step.node_id, left);
		return { step, messages: queue.splice(0, left ? 1 : queue.length) };
	});
	return {
		entries,
		rest: run.messages.filter((m) => pending.get(m.node_id)?.includes(m)),
	};
}

const STEP_ICONS: Record<string, typeof Send> = {
	like_comment: Heart,
	public_reply: MessageSquareReply,
	send_message: Send,
	condition: Split,
};

function Message({
	message,
	language,
	t,
}: {
	message: SentMessage;
	language: Language;
	t: Texts;
}) {
	const a = t.activity;
	const undelivered =
		message.status === "failed" || message.status === "unknown";
	return (
		<div className="message">
			<div className="message-head">
				<span>{a.kinds[message.kind] ?? message.kind}</span>
				<Badge state={message.status}>{a.messageStatus[message.status]}</Badge>
			</div>
			{message.text && <p className="message-text">{message.text}</p>}
			{undelivered && (
				<p className="reason">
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
				</p>
			)}
		</div>
	);
}

function Run({
	uri,
	back,
	t,
	language,
}: {
	uri: string;
	back: string;
	t: Texts;
	language: Language;
}) {
	const [run, setRun] = useState<RunDetail | null>();
	const [attempt, setAttempt] = useState(0);
	useEffect(() => {
		let current = true;
		setRun(undefined);
		fetch(uri)
			.then((res) => (res.ok ? res.json() : Promise.reject()))
			.then((data: RunDetail) => current && setRun(data))
			.catch(() => current && setRun(null));
		return () => {
			current = false;
		};
	}, [uri, attempt]);
	const a = t.activity;
	const reason = run && runReason(run, language);
	const { entries, rest } = run ? timeline(run) : { entries: [], rest: [] };
	const Origin = run?.started_by === "tap" ? MousePointerClick : MessageCircle;
	return (
		<div className="page narrow">
			<Link className="back" to={back}>
				<ArrowLeft aria-hidden="true" />
				{a.title}
			</Link>
			{run === undefined ? (
				<Skeleton t={t} />
			) : run === null ? (
				<LoadError onRetry={() => setAttempt((n) => n + 1)} t={t} />
			) : (
				<>
					<div className="page-head">
						<h1>{run.username ? `@${run.username}` : a.unknownContact}</h1>
						<Badge state={run.outcome}>{a.outcomes[run.outcome]}</Badge>
					</div>
					{reason && (
						<p className={`callout${run.outcome === "failed" ? " bad" : ""}`}>
							{reason}
						</p>
					)}
					<ol className="timeline">
						<li>
							<span className="timeline-icon">
								<Origin aria-hidden="true" />
							</span>
							<div>
								<div className="timeline-head">
									<strong>{a.origins[run.started_by]}</strong>
									<time dateTime={run.started_at}>
										{formatTime(run.started_at, language)}
									</time>
								</div>
								{run.comment_text !== null && (
									<p className="message-text">“{run.comment_text}”</p>
								)}
							</div>
						</li>
						{entries.map(({ step, messages }, index) => {
							const Icon = STEP_ICONS[step.node_type] ?? Workflow;
							return (
								// Steps can repeat a node; their position is their identity.
								<li key={index}>
									<span className="timeline-icon">
										<Icon aria-hidden="true" />
									</span>
									<div>
										<div className="timeline-head">
											<strong>
												{a.stepTypes[step.node_type] ?? step.node_type}
											</strong>
											<time dateTime={step.executed_at}>
												{formatTime(step.executed_at, language)}
											</time>
										</div>
										{messages.map((message) => (
											<Message
												key={message.id}
												language={language}
												message={message}
												t={t}
											/>
										))}
									</div>
								</li>
							);
						})}
					</ol>
					{!entries.length && <p className="hint">{a.noSteps}</p>}
					{rest.length > 0 && (
						<section>
							<h2>{a.messages}</h2>
							{rest.map((message) => (
								<Message
									key={message.id}
									language={language}
									message={message}
									t={t}
								/>
							))}
						</section>
					)}
					<p className="hint">
						{fill(a.version, { number: run.flow_version })}
					</p>
				</>
			)}
		</div>
	);
}
