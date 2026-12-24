import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowLeft, History } from "lucide-react";
import { fill, formatTime } from "./Activity";
import type { HeldEvent } from "./generated/HeldEvent";
import type { HeldEventPage } from "./generated/HeldEventPage";
import type { Language, Texts } from "./i18n";
import { reasonText } from "./reasons";

/** Longest delay setTimeout supports; a pause may last longer. */
const MAX_DELAY = 2 ** 31 - 1;

type Props = {
	accountId: string;
	t: Texts;
	language: Language;
	onBack: () => void;
};

/**
 * The Account's held events, newest first: matching comments and taps that
 * started nothing, with a way to resume contacts that are still paused.
 */
export function HeldEvents({ accountId, t, language, onBack }: Props) {
	const base = `/api/accounts/${accountId}`;
	const [events, setEvents] = useState<HeldEvent[]>();
	const [next, setNext] = useState<string | null>(null);
	const [failed, setFailed] = useState(false);
	const [notice, setNotice] = useState<string>();
	const [busy, setBusy] = useState(false);
	const [now, setNow] = useState(Date.now);
	// Only the latest load counts, and none that started before a resume.
	const revision = useRef(0);
	const load = useCallback(
		async (cursor: string | null) => {
			const request = ++revision.current;
			try {
				const query = cursor ? `?cursor=${encodeURIComponent(cursor)}` : "";
				const res = await fetch(`${base}/held-events${query}`);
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
		[base],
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
			setNotice(fill(h.resumed, { contact: name(event) }));
			setFailed(false);
		} catch {
			setFailed(true);
		} finally {
			setBusy(false);
		}
	}
	return (
		<div className="activity">
			<button className="back" type="button" onClick={onBack}>
				<ArrowLeft size={17} />
				{t.back}
			</button>
			<div className="heading">
				<h1>{h.title}</h1>
			</div>
			<p>{h.hint}</p>
			{failed && <p role="alert">{t.failed}</p>}
			{notice && <p role="status">{notice}</p>}
			{events === undefined ? (
				!failed && <p role="status">{t.loading}</p>
			) : events.length === 0 ? (
				<div className="empty">
					<History size={36} />
					{h.none}
				</div>
			) : (
				<>
					<ul className="messages">
						{events.map((event) => (
							<li key={event.id}>
								<div className="row">
									<strong>{name(event)}</strong>
									<time dateTime={event.received_at}>
										{formatTime(event.received_at, language)}
									</time>
								</div>
								<p>
									{event.kind === "comment" ? `“${event.text ?? ""}”` : h.tap}
								</p>
								<small className="reason">
									{reasonText(event.reason, language)}
								</small>
								{event.paused_until && Date.parse(event.paused_until) > now && (
									<div className="row">
										<small className="reason">
											{fill(h.pausedUntil, {
												time: formatTime(event.paused_until, language),
											})}
										</small>
										<button
											className="activity-link"
											type="button"
											disabled={busy}
											aria-label={`${h.resume} ${name(event)}`}
											onClick={() => resume(event)}
										>
											{h.resume}
										</button>
									</div>
								)}
							</li>
						))}
					</ul>
					{next && (
						<button type="button" disabled={busy} onClick={() => more(next)}>
							{t.activity.more}
						</button>
					)}
				</>
			)}
		</div>
	);
}
