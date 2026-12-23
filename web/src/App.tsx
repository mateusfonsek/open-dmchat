import { useEffect, useRef, useState } from "react";
import {
	ArrowRight,
	ArrowLeftRight,
	BriefcaseBusiness,
	Globe2,
	Heart,
	LogOut,
	MessageCircleMore,
	Send,
	Settings2,
	Workflow,
} from "lucide-react";
import { Automations } from "./Automations";
import { Settings } from "./Settings";
import type { Account } from "./generated/Account";
import { initialLanguage, messages, type Language } from "./i18n";

function Identity({ account }: { account: Account }) {
	const [expired, setExpired] = useState<string>();
	return (
		<>
			{account.picture && expired !== account.picture ? (
				<img
					alt=""
					onError={(event) =>
						setExpired(event.currentTarget.getAttribute("src") ?? undefined)
					}
					referrerPolicy="no-referrer"
					src={account.picture}
				/>
			) : (
				<span className="avatar">{account.username[0]?.toUpperCase()}</span>
			)}
			<strong>@{account.username}</strong>
		</>
	);
}

function Artwork() {
	return (
		<div className="art" aria-hidden="true">
			<div className="orbit" />
			<div className="bubble">
				<i />
				<i />
				<i />
			</div>
			<div className="heart">
				<Heart fill="currentColor" size={42} />
			</div>
			<div className="plane">
				<Send size={65} strokeWidth={1.7} />
			</div>
		</div>
	);
}

export function App() {
	const revision = useRef(0);
	const [language, setLanguage] = useState(initialLanguage);
	const t = messages[language];
	const [accounts, setAccounts] = useState<Account[] | null>();
	const [selected, setSelected] = useState<string>();
	const [view, setView] = useState<"automations" | "settings">("automations");
	const [failed, setFailed] = useState(false);
	const [authError, setAuthError] = useState(() =>
		new URLSearchParams(location.search).has("signin"),
	);
	const active =
		accounts?.length === 1
			? accounts[0]
			: accounts?.find((a) => a.id === selected);
	useEffect(() => {
		document.documentElement.lang = language;
	}, [language]);
	useEffect(() => {
		if (authError) history.replaceState(null, "", "/");
	}, [authError]);
	useEffect(() => {
		async function refresh() {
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
		}
		refresh();
		window.addEventListener("focus", refresh);
		return () => {
			revision.current++;
			window.removeEventListener("focus", refresh);
		};
	}, []);
	async function logout() {
		try {
			const res = await fetch("/api/auth/logout", { method: "POST" });
			if (!res.ok) throw Error();
			revision.current++;
			setFailed(false);
			setAccounts(null);
			setSelected(undefined);
			setAuthError(false);
		} catch {
			setFailed(true);
		}
	}
	const enter = (
		<a className="primary" href="/api/auth/start">
			{accounts ? t.again : t.enter}
			<ArrowRight size={19} />
		</a>
	);
	return (
		<>
			<header>
				<div className="brand">
					<MessageCircleMore size={30} />
					DMChat
				</div>
				<label>
					<Globe2 size={17} />
					<select
						aria-label={t.language}
						value={language}
						onChange={(e) => {
							setLanguage(e.target.value as Language);
							localStorage.setItem("language", e.target.value);
						}}
					>
						<option value="en">English</option>
						<option value="pt-BR">Português (Brasil)</option>
					</select>
				</label>
				{accounts && (
					<button type="button" onClick={logout}>
						<LogOut size={17} />
						{t.out}
					</button>
				)}
			</header>
			<main>
				{authError && <p role="alert">{t.authError}</p>}
				{failed ? (
					<div role="alert">
						{t.failed}{" "}
						<button type="button" onClick={() => location.reload()}>
							{t.retry}
						</button>
					</div>
				) : accounts === undefined ? (
					<p role="status">{t.loading}</p>
				) : accounts === null ? (
					<section className="login">
						<Artwork />
						<div className="copy">
							<h1>{t.title}</h1>
							<p>{t.intro}</p>
							{enter}
							<aside>
								<BriefcaseBusiness size={19} />
								{t.requirement}
							</aside>
						</div>
					</section>
				) : !active ? (
					<section className="picker">
						<h1>{accounts.length ? t.choose : t.empty}</h1>
						{accounts.length ? (
							accounts.map((a) => (
								<button
									className="row"
									type="button"
									key={a.id}
									onClick={() => setSelected(a.id)}
								>
									<Identity account={a} />
									<ArrowRight size={19} />
								</button>
							))
						) : (
							<>
								<p>{t.help}</p>
								{enter}
							</>
						)}
					</section>
				) : (
					<section className="shell" key={active.id}>
						<div className="row">
							<Identity account={active} />
							<div className="nav">
								{view === "automations" ? (
									<button type="button" onClick={() => setView("settings")}>
										<Settings2 size={17} />
										{t.settings}
									</button>
								) : (
									<button type="button" onClick={() => setView("automations")}>
										<Workflow size={17} />
										{t.automations}
									</button>
								)}
								{accounts.length > 1 && (
									<button
										type="button"
										onClick={() => {
											setSelected(undefined);
											setView("automations");
										}}
									>
										<ArrowLeftRight size={17} />
										{t.change}
									</button>
								)}
							</div>
						</div>
						{active.disconnected && (
							<div role="alert">
								{t.disconnected}
								{enter}
							</div>
						)}
						{view === "settings" ? (
							<Settings accountId={active.id} t={t} />
						) : (
							<Automations accountId={active.id} t={t} language={language} />
						)}
					</section>
				)}
			</main>
		</>
	);
}
