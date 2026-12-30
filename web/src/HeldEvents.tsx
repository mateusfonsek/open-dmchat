import { useCallback, useEffect, useRef, useState } from "react";
import { Trash2 } from "lucide-react";
import { fill, formatTime } from "./Activity";
import type { HeldEvent } from "./generated/HeldEvent";
import type { HeldEventPage } from "./generated/HeldEventPage";
import type { Language, Texts } from "./i18n";
import { reasonText } from "./reasons";
import {
	Badge,
	ConfirmDialog,
	LoadError,
	type Notice,
	Skeleton,
	Toast,
} from "./ui";

/** Longest delay setTimeout supports; a pause may last longer. */
const MAX_DELAY = 2 ** 31 - 1;

type Props = {
	accountId: string;
	t: Texts;
	language: Language;
	/** A contact was resumed: whoever counts paused contacts looks again. */
	onResumed?: () => void;
};

/**
 * The Account's held events, newest first: matching comments and taps that
 * started nothing. Opens on the contacts that are still paused, who can be
 * resumed; the rest is history, which can be cleared.
 */
export function HeldEvents({ accountId, t, language, onResumed }: Props) {
	const base = `/api/accounts/${accountId}`;
	const [view, setView] = useState<"paused" | "all">("paused");
	const [clearing, setClearing] = useState(false);
	const [events, setEvents] = useState<HeldEvent[]>();
	const [next, setNext] = useState<string | null>(null);
	const [failed, setFailed] = useState(false);
	const [notice, setNotice] = useState<Notice>();
	const [asking, setAsking] = useState<HeldEvent>();
	const [busy, setBusy] = useState(false);
	const [now, setNow] = useState(Date.now);
	// Only the latest load counts, and none that started before a resume.
	const revision = useRef(0);
	const load = useCallback(
		async (cursor: string | null) => {
			const request = ++revision.current;
			try {
				const query = new URLSearchParams();
				if (view === "paused") query.set("paused", "true");
				if (cursor) query.set("cursor", cursor);
				const res = await fetch(
					`${base}/held-events${query.size ? `?${query}` : ""}`,
				);
				if (!res.ok) throw Error();
				const page: HeldEventPage = await res.json();
				if (request !== revision.current) return;
				setEvents((items) =>
					cursor ? [...(items ?? []), ...page.events] : page.events,
				);
				setNext(page.next_cursor);
				setFailed(false);
			} catch {
				if (request === revision.current) setFailed(true);
			}
		},
		[base, view],
	);
	useEffect(() => {
		// Leaves the buttons enabled: the click that focuses the window may be
		// on one of them.
		function refresh() {
			setNow(Date.now());
			load(null);
		}
		refresh();
		window.addEventListener("focus", refresh);
		return () => {
			revision.current++;
			window.removeEventListener("focus", refresh);
		};
	}, [load]);
	// Pauses end while the list is open: look again at the next deadline.
	useEffect(() => {
		const deadlines = (events ?? [])
			.map((e) => (e.paused_until ? Date.parse(e.paused_until) : 0))
			.filter((until) => until > now);
		if (!deadlines.length) return;
		const delay = Math.max(0, Math.min(...deadlines) - Date.now());
		const timer = setTimeout(
			() => setNow(Date.now()),
			Math.min(delay + 1, MAX_DELAY),
		);
		return () => clearTimeout(timer);
	}, [events, now]);
	async function more(cursor: string) {
		setBusy(true);
		await load(cursor);
		setBusy(false);
	}
	const h = t.held;
	const name = (event: HeldEvent) =>
		event.username ? `@${event.username}` : t.activity.unknownContact;
	async function resume(event: HeldEvent) {
		setBusy(true);
		setNotice(undefined);
		try {
			const res = await fetch(`${base}/contacts/${event.contact_id}/resume`, {
				method: "POST",
			});
			if (!res.ok) throw Error();
			revision.current++;
			setEvents((items) =>
				items?.map((e) =>
					e.contact_id === event.contact_id ? { ...e, paused_until: null } : e,
				),
			);
			setNotice({ text: fill(h.resumed, { contact: name(event) }) });
			onResumed?.();
		} catch {
			setNotice({ text: t.failed, bad: true });
		} finally {
			setBusy(false);
			setAsking(undefined);
		}
	}
	async function clear() {
		setBusy(true);
		setNotice(undefined);
		try {
			const res = await fetch(`${base}/held-events`, { method: "DELETE" });
			if (!res.ok) throw Error();
			await load(null);
			setNotice({ text: h.cleared });
		} catch {
			setNotice({ text: t.failed, bad: true });
		} finally {
			setBusy(false);
			setClearing(false);
		}
	}
	const isPaused = (event: HeldEvent) =>
		!!event.paused_until && Date.parse(event.paused_until) > now;
	// A contact leaves the paused view as soon as its pause ends.
	const shown = view === "paused" ? events?.filter(isPaused) : events;
	return (
		<div className="page narrow">
			<div className="page-head">
				<div>
					<h1>{h.title}</h1>
					<p className="lead">{h.hint}</p>
				</div>
			</div>
			<div className="held-tools">
				<fieldset className="segmented">
					<legend className="sr-only">{h.show}</legend>
					{(["paused", "all"] as const).map((name) => (
						<button
							aria-pressed={view === name}
							key={name}
							onClick={() => {
								if (name === view) return;
								setEvents(undefined);
								setNext(null);
								setView(name);
							}}
							type="button"
						>
							{h.views[name]}
						</button>
					))}
				</fieldset>
				{view === "all" && events?.some((e) => !isPaused(e)) && (
					<button
						className="btn"
						disabled={busy}
						onClick={() => setClearing(true)}
						type="button"
					>
						<Trash2 aria-hidden="true" />
						{h.clear}
					</button>
				)}
			</div>
			{failed && <LoadError onRetry={() => load(null)} t={t} />}
			{shown === undefined ? (
				!failed && <Skeleton t={t} />
			) : shown.length === 0 && !next ? (
				<div className="empty">
					<p>{view === "paused" ? h.nonePaused : h.none}</p>
				</div>
			) : (
				<>
					<ul className="rows held">
						{shown.map((event) => {
							const paused = isPaused(event) ? event.paused_until : null;
							return (
								<li key={event.id}>
									<div className="row-main">
										<strong>{name(event)}</strong>
										<time dateTime={event.received_at}>
											{formatTime(event.received_at, language)}
										</time>
										<p className="message-text">
											{event.kind === "comment"
												? `“${event.text ?? ""}”`
												: h.tap}
										</p>
										<small>{reasonText(event.reason, language)}</small>
									</div>
									{paused && (
										<div className="held-pause">
											<Badge state="waiting">
												{fill(h.pausedUntil, {
													time: formatTime(paused, language),
												})}
											</Badge>
											<button
												aria-label={`${h.resume} ${name(event)}`}
												className="btn"
												disabled={busy}
												onClick={() => setAsking(event)}
												type="button"
											>
												{h.resume}
											</button>
										</div>
									)}
								</li>
							);
						})}
					</ul>
					{next && (
						<button
							className="btn more"
							disabled={busy}
							onClick={() => more(next)}
							type="button"
						>
							{t.activity.more}
						</button>
					)}
				</>
			)}
			{asking && (
				<ConfirmDialog
					busy={busy}
					cancel={t.cancel}
					confirm={h.resumeConfirm}
					onCancel={() => setAsking(undefined)}
					onConfirm={() => resume(asking)}
					title={fill(h.resumeTitle, { contact: name(asking) })}
				>
					{h.resumeBody}
				</ConfirmDialog>
			)}
			{clearing && (
				<ConfirmDialog
					busy={busy}
					cancel={t.cancel}
					confirm={h.clear}
					danger
					onCancel={() => setClearing(false)}
					onConfirm={clear}
					title={h.clearTitle}
				>
					{h.clearBody}
				</ConfirmDialog>
			)}
			<Toast notice={notice} onClose={() => setNotice(undefined)} t={t} />
		</div>
	);
}
