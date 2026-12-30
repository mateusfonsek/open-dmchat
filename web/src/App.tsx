import { useEffect, useRef, useState } from "react";
import {
	BriefcaseBusiness,
	ChevronRight,
	CircleAlert,
	MessageCircleMore,
} from "lucide-react";
import { Automations } from "./Automations";
import type { Account } from "./generated/Account";
import { HeldEvents } from "./HeldEvents";
import { initialLanguage, messages, type Language, type Texts } from "./i18n";
import { SampleConversation } from "./Preview";
import { navigate, paths, useRoute } from "./router";
import { Settings } from "./Settings";
import { LanguageSelect, Shell, useHeldCount } from "./Shell";
import { Avatar, LoadError, type Notice, Toast } from "./ui";

function SignIn({ t, failed }: { t: Texts; failed: boolean }) {
	return (
		<section className="login">
			<div className="login-copy">
				<h1>{t.title}</h1>
				<p>{t.intro}</p>
				{failed && (
					<div className="callout bad" role="alert">
						<CircleAlert aria-hidden="true" />
						<p>{t.authError}</p>
					</div>
				)}
				<a className="btn primary large" href="/api/auth/start">
					{t.enter}
				</a>
				<p className="login-note">
					<BriefcaseBusiness aria-hidden="true" />
					{t.requirement}
				</p>
			</div>
			<SampleConversation t={t} />
		</section>
	);
}

export function App() {
	const route = useRoute();
	const revision = useRef(0);
	const [language, setLanguage] = useState(initialLanguage);
	const t = messages[language];
	const [accounts, setAccounts] = useState<Account[] | null>();
	const [selected, setSelected] = useState(
		() => localStorage.getItem("account") ?? undefined,
	);
	const [failed, setFailed] = useState(false);
	const [notice, setNotice] = useState<Notice>();
	const [authError] = useState(() =>
		new URLSearchParams(location.search).has("signin"),
	);
	const active =
		accounts?.length === 1
			? accounts[0]
			: accounts?.find((a) => a.id === selected);
	const held = useHeldCount(active?.id, JSON.stringify(route));

	useEffect(() => {
		document.documentElement.lang = language;
	}, [language]);

	const load = useRef(async () => {
		const request = ++revision.current;
		try {
			const res = await fetch("/api/accounts");
			if (!res.ok && res.status !== 401) throw Error();
			const data: Account[] | null = res.ok ? await res.json() : null;
			if (request === revision.current) {
				setAccounts(data);
				setFailed(false);
			}
		} catch {
			if (request === revision.current) setFailed(true);
		}
	}).current;
	useEffect(() => {
		load();
		window.addEventListener("focus", load);
		return () => {
			revision.current++;
			window.removeEventListener("focus", load);
		};
	}, [load]);

	// The path always matches what the session allows to see.
	let redirect: string | undefined;
	if (accounts === null) {
		if (route.name !== "login") redirect = paths.login;
	} else if (accounts && !active) {
		if (route.name !== "accounts") redirect = paths.accounts;
	} else if (
		accounts &&
		(route.name === "login" ||
			route.name === "unknown" ||
			(route.name === "accounts" && accounts.length === 1))
	)
		redirect = paths.automations;
	useEffect(() => {
		if (redirect) navigate(redirect, { replace: true });
	}, [redirect]);

	function changeLanguage(next: Language) {
		setLanguage(next);
		localStorage.setItem("language", next);
	}
	function select(id: string) {
		setSelected(id);
		localStorage.setItem("account", id);
		navigate(paths.automations);
	}
	async function signOut() {
		try {
			const res = await fetch("/api/auth/logout", { method: "POST" });
			if (!res.ok) throw Error();
			revision.current++;
			localStorage.removeItem("account");
			setSelected(undefined);
			setAccounts(null);
		} catch {
			setNotice({ text: t.failed, bad: true });
		}
	}

	const toast = (
		<Toast notice={notice} onClose={() => setNotice(undefined)} t={t} />
	);
	// A failed refresh keeps the screen that is already open.
	if (accounts === undefined || redirect)
		return (
			<div className="center">
				{failed ? (
					<LoadError onRetry={load} t={t} />
				) : (
					<p role="status">{t.loading}</p>
				)}
			</div>
		);
	if (!active || route.name === "accounts")
		return (
			<div className="outside">
				<header>
					<span className="brand">
						<MessageCircleMore aria-hidden="true" />
						DMChat
					</span>
					<LanguageSelect language={language} onChange={changeLanguage} t={t} />
					{accounts && (
						<button className="btn quiet" onClick={signOut} type="button">
							{t.out}
						</button>
					)}
				</header>
				<main>
					{!accounts ? (
						<SignIn failed={authError} t={t} />
					) : (
						<section className="picker">
							<h1>{accounts.length ? t.choose : t.empty}</h1>
							{accounts.length ? (
								<ul>
									{accounts.map((a) => (
										<li key={a.id}>
											<button onClick={() => select(a.id)} type="button">
												<Avatar picture={a.picture} username={a.username} />
												<strong>@{a.username}</strong>
												{a.disconnected && <small>{t.disconnectedShort}</small>}
												<ChevronRight aria-hidden="true" />
											</button>
										</li>
									))}
								</ul>
							) : (
								<>
									<p>{t.help}</p>
									<a className="btn primary large" href="/api/auth/start">
										{t.again}
									</a>
								</>
							)}
						</section>
					)}
				</main>
				{toast}
			</div>
		);
	return (
		<Shell
			account={active}
			accounts={accounts ?? []}
			held={held.label}
			language={language}
			onLanguage={changeLanguage}
			onSelect={select}
			onSignOut={signOut}
			route={route}
			t={t}
		>
			{active.disconnected && (
				<div className="callout bad banner" role="alert">
					<CircleAlert aria-hidden="true" />
					<p>{t.disconnected}</p>
					<a className="btn" href="/api/auth/start">
						{t.again}
					</a>
				</div>
			)}
			{route.name === "settings" ? (
				<Settings accountId={active.id} key={active.id} t={t} />
			) : route.name === "held" ? (
				<HeldEvents
					accountId={active.id}
					key={active.id}
					language={language}
					onResumed={held.refresh}
					t={t}
				/>
			) : (
				<Automations
					account={active}
					key={active.id}
					language={language}
					t={t}
				/>
			)}
			{toast}
		</Shell>
	);
}
