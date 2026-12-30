import { useCallback, useEffect, useRef, useState } from "react";
import { History, Image, LayoutGrid, Plus, Search } from "lucide-react";
import { Activity } from "./Activity";
import {
	answersOf,
	pictureOf,
	scopeOf,
	Status,
	titleOf,
	Trigger,
} from "./automation";
import { Editor } from "./Editor";
import type { Account } from "./generated/Account";
import type { Automation } from "./generated/Automation";
import type { AutomationStatus } from "./generated/AutomationStatus";
import type { MediaItem } from "./generated/MediaItem";
import type { Language, Texts } from "./i18n";
import { Link, navigate, paths, useRoute } from "./router";
import {
	ConfirmDialog,
	LoadError,
	type Notice,
	Skeleton,
	Switch,
	Toast,
} from "./ui";

const TEMPLATE = "comment-to-dm-link";

export type Lifecycle = "deactivate" | "reactivate" | "delete";

type Props = { account: Account; t: Texts; language: Language };

/** Lower case without accents, so a search matches as keywords do. */
const fold = (text: string) =>
	text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** The Account's automations: the list, the editor and each one's Activity. */
export function Automations({ account, t, language }: Props) {
	const route = useRoute();
	const base = `/api/accounts/${account.id}/automations`;
	const [list, setList] = useState<Automation[]>();
	const [failed, setFailed] = useState(false);
	const [notice, setNotice] = useState<Notice>();
	const [busy, setBusy] = useState(false);
	const [asking, setAsking] = useState<{
		action: Lifecycle;
		automation: Automation;
	}>();
	const [posts, setPosts] = useState<MediaItem[] | null>();
	const [postsAttempt, setPostsAttempt] = useState(0);
	// The editor stays mounted while its Activity is open, so unsaved edits
	// are still there on the way back.
	const [editing, setEditing] = useState<string>();
	const id =
		route.name === "automation" || route.name === "activity"
			? route.id
			: undefined;
	const next =
		route.name === "automation"
			? route.id
			: editing === id
				? editing
				: undefined;
	if (next !== editing) setEditing(next);

	const mounted = useRef(true);
	const load = useCallback(() => {
		setFailed(false);
		fetch(base)
			.then((res) => (res.ok ? res.json() : Promise.reject()))
			.then((data: Automation[]) => mounted.current && setList(data))
			.catch(() => mounted.current && setFailed(true));
	}, [base]);
	useEffect(() => {
		mounted.current = true;
		load();
		return () => {
			mounted.current = false;
		};
	}, [load]);

	// The list works without the posts; the editor's picker needs them.
	const needsPosts =
		!!next || !!list?.some((a) => scopeOf(a).scope === "specific");
	useEffect(() => {
		if (!needsPosts) return;
		let current = true;
		setPosts(undefined);
		fetch(`/api/accounts/${account.id}/media`)
			.then((res) => (res.ok ? res.json() : Promise.reject()))
			.then((data: MediaItem[]) => current && setPosts(data))
			.catch(() => current && setPosts(null));
		return () => {
			current = false;
		};
	}, [account.id, needsPosts, postsAttempt]);

	const replace = (saved: Automation) =>
		setList((items) => items?.map((a) => (a.id === saved.id ? saved : a)));

	async function create() {
		setNotice(undefined);
		setBusy(true);
		try {
			const res = await fetch(base, {
				method: "POST",
				headers: { "content-type": "application/json" },
				body: JSON.stringify({ template_id: TEMPLATE, language }),
			});
			if (!res.ok) throw Error();
			const created: Automation = await res.json();
			setList((items) => [created, ...(items ?? [])]);
			navigate(paths.automation(created.id));
		} catch {
			setNotice({ text: t.failed, bad: true });
		} finally {
			setBusy(false);
		}
	}

	async function run(action: Lifecycle, automation: Automation) {
		setBusy(true);
		setNotice(undefined);
		try {
			const uri = `${base}/${automation.id}`;
			const res =
				action === "delete"
					? await fetch(uri, { method: "DELETE" })
					: await fetch(`${uri}/${action}`, { method: "POST" });
			if (res.status === 409) {
				setNotice({ text: t.conflict, bad: true });
				return;
			}
			if (!res.ok) throw Error();
			if (action === "delete") {
				setList((items) => items?.filter((a) => a.id !== automation.id));
				setEditing(undefined);
				navigate(paths.automations, { force: true });
				setNotice({ text: t.deleted });
				return;
			}
			replace(await res.json());
			setNotice({
				text: action === "deactivate" ? t.deactivated : t.activated,
			});
		} catch {
			setNotice({ text: t.failed, bad: true });
		} finally {
			setBusy(false);
			setAsking(undefined);
		}
	}

	/** Runs the action, asking first when it has a consequence to explain. */
	function request(action: Lifecycle, automation: Automation) {
		if (action === "reactivate" && !automation.has_unpublished_changes)
			run(action, automation);
		else setAsking({ action, automation });
	}

	const open = list?.find((a) => a.id === id);
	const shared = (
		<>
			{asking && (
				<ConfirmDialog
					busy={busy}
					cancel={t.cancel}
					confirm={t.ask[asking.action].confirm}
					danger={asking.action === "delete"}
					onCancel={() => setAsking(undefined)}
					onConfirm={() => run(asking.action, asking.automation)}
					title={t.ask[asking.action].title.replace("{name}", () =>
						titleOf(asking.automation, t),
					)}
				>
					{t.ask[asking.action].body}
				</ConfirmDialog>
			)}
			<Toast notice={notice} onClose={() => setNotice(undefined)} t={t} />
		</>
	);
	if (!list)
		return (
			<div className="page">
				<h1 className={id ? "sr-only" : undefined}>{t.automations}</h1>
				{failed ? <LoadError onRetry={load} t={t} /> : <Skeleton t={t} />}
			</div>
		);
	if (id && !open)
		return (
			<div className="page">
				<div className="empty">
					<h1>{t.notFound}</h1>
					<p>{t.notFoundHint}</p>
					<Link className="btn" to={paths.automations}>
						{t.back}
					</Link>
				</div>
				{shared}
			</div>
		);
	if (open)
		return (
			<>
				{next && (
					<div className="editor-host" hidden={route.name === "activity"}>
						<Editor
							account={account}
							automation={open}
							busy={busy}
							key={open.id}
							language={language}
							onBusy={setBusy}
							onLifecycle={(action) => request(action, open)}
							onNotice={setNotice}
							onPostsRetry={() => setPostsAttempt((n) => n + 1)}
							onRenamed={(name) =>
								setList((items) =>
									items?.map((a) => (a.id === open.id ? { ...a, name } : a)),
								)
							}
							onSaved={replace}
							posts={posts}
							t={t}
						/>
					</div>
				)}
				{route.name === "activity" && (
					<Activity
						accountId={account.id}
						automation={open}
						key={open.id}
						language={language}
						posts={posts}
						runId={route.run}
						t={t}
					/>
				)}
				{shared}
			</>
		);
	return (
		<div className="page">
			<List
				busy={busy}
				list={list}
				onCreate={create}
				onLifecycle={request}
				posts={posts}
				t={t}
			/>
			{shared}
		</div>
	);
}

function List({
	list,
	posts,
	busy,
	onCreate,
	onLifecycle,
	t,
}: {
	list: Automation[];
	posts?: MediaItem[] | null;
	busy: boolean;
	onCreate: () => void;
	onLifecycle: (action: Lifecycle, automation: Automation) => void;
	t: Texts;
}) {
	const [query, setQuery] = useState("");
	const [status, setStatus] = useState<AutomationStatus>();
	const create = (className: string) => (
		<button
			className={`btn primary ${className}`}
			disabled={busy}
			onClick={onCreate}
			type="button"
		>
			<Plus aria-hidden="true" />
			{t.newAutomation}
		</button>
	);
	if (!list.length)
		return (
			<>
				<div className="page-head">
					<h1>{t.automations}</h1>
				</div>
				<div className="first-run">
					<h2>{t.firstRun.title}</h2>
					<ol>
						{t.firstRun.steps.map((step) => (
							<li key={step.title}>
								<strong>{step.title}</strong>
								<p>{step.body}</p>
							</li>
						))}
					</ol>
					{create("large")}
				</div>
			</>
		);
	const words = fold(query).trim();
	const shown = list.filter(
		(a) =>
			(!status || a.status === status) &&
			(!words ||
				fold([a.name ?? "", ...answersOf(a).keywords].join("\n")).includes(
					words,
				)),
	);
	return (
		<>
			<div className="page-head">
				<h1>{t.automations}</h1>
				{create("floating")}
			</div>
			<div className="tools">
				<label className="search">
					<Search aria-hidden="true" />
					<input
						aria-label={t.search}
						onChange={(event) => setQuery(event.target.value)}
						placeholder={t.search}
						type="search"
						value={query}
					/>
				</label>
				<fieldset className="filters">
					<legend className="sr-only">{t.filter}</legend>
					{([undefined, "active", "inactive", "draft"] as const).map((s) => (
						<button
							aria-pressed={status === s}
							key={s ?? "all"}
							onClick={() => setStatus(s)}
							type="button"
						>
							{s ? t.filters[s] : t.filters.all}
							<span>
								{s ? list.filter((a) => a.status === s).length : list.length}
							</span>
						</button>
					))}
				</fieldset>
			</div>
			{shown.length ? (
				<ul className="automations">
					{shown.map((a) => (
						<Row
							automation={a}
							busy={busy}
							key={a.id}
							onLifecycle={onLifecycle}
							posts={posts}
							t={t}
						/>
					))}
				</ul>
			) : (
				<div className="empty">
					<p>{t.noMatches}</p>
					<button
						className="btn"
						onClick={() => {
							setQuery("");
							setStatus(undefined);
						}}
						type="button"
					>
						{t.clearFilters}
					</button>
				</div>
			)}
		</>
	);
}

function Row({
	automation,
	posts,
	busy,
	onLifecycle,
	t,
}: {
	automation: Automation;
	posts?: MediaItem[] | null;
	busy: boolean;
	onLifecycle: (action: Lifecycle, automation: Automation) => void;
	t: Texts;
}) {
	const { scope, mediaId } = scopeOf(automation);
	const picture = pictureOf(posts?.find((p) => p.id === mediaId));
	const title = titleOf(automation, t);
	const active = automation.status === "active";
	return (
		<li>
			<Link className="automation-main" to={paths.automation(automation.id)}>
				<span className="thumb">
					{picture ? (
						<img alt="" referrerPolicy="no-referrer" src={picture} />
					) : scope === "any" ? (
						<LayoutGrid aria-hidden="true" />
					) : (
						<Image aria-hidden="true" />
					)}
				</span>
				<span>
					<strong>{title}</strong>
					<span className="sentence">
						<Trigger automation={automation} posts={posts} t={t} />
					</span>
				</span>
			</Link>
			<Status automation={automation} t={t} />
			<div className="automation-actions">
				<Link
					aria-label={`${t.activity.title}: ${title}`}
					className="btn"
					to={paths.activity(automation.id)}
				>
					<History aria-hidden="true" />
					{t.activity.title}
				</Link>
				{automation.status === "draft" ? (
					<Link
						aria-label={`${t.continue}: ${title}`}
						className="btn"
						to={paths.automation(automation.id)}
					>
						{t.continue}
					</Link>
				) : (
					<label className="switch-target" htmlFor={`active-${automation.id}`}>
						<Switch
							id={`active-${automation.id}`}
							aria-label={t.runs.replace("{name}", () => title)}
							checked={active}
							disabled={busy}
							onChange={() =>
								onLifecycle(active ? "deactivate" : "reactivate", automation)
							}
						/>
					</label>
				)}
			</div>
		</li>
	);
}
