import { type ReactNode, useCallback, useEffect, useState } from "react";
import {
	Check,
	ChevronsUpDown,
	Hand,
	Languages,
	LogOut,
	PanelLeftClose,
	PanelLeftOpen,
	Settings2,
	Zap,
} from "lucide-react";
import type { Account } from "./generated/Account";
import type { HeldEventPage } from "./generated/HeldEventPage";
import type { Language, Texts } from "./i18n";
import { Logo } from "./Logo";
import { Link, paths, type Route } from "./router";
import { Avatar, Menu, useMedia } from "./ui";

const LANGUAGES: [Language, code: string, name: string][] = [
	["pt-BR", "PT", "Português (Brasil)"],
	["en", "EN", "English"],
];

/** Both languages in sight, one tap away; each is named in itself. */
export function LanguageSwitch({
	language,
	onChange,
	t,
}: {
	language: Language;
	onChange: (language: Language) => void;
	t: Texts;
}) {
	return (
		<fieldset className="segmented language">
			<legend className="sr-only">{t.language}</legend>
			{LANGUAGES.map(([value, code, name]) => (
				<button
					aria-label={`${code}, ${name}`}
					aria-pressed={language === value}
					key={value}
					lang={value}
					onClick={() => onChange(value)}
					title={name}
					type="button"
				>
					{code}
				</button>
			))}
		</fieldset>
	);
}

/**
 * How many contacts can be resumed now, among the Account's latest held
 * events. Older pages are not read, so a trailing "+" says there may be more.
 */
export function useHeldCount(accountId: string | undefined, path: string) {
	const [held, setHeld] = useState<{ account: string; label: string }>();
	const refresh = useCallback(async () => {
		if (!accountId) return;
		try {
			const res = await fetch(`/api/accounts/${accountId}/held-events`);
			if (!res.ok) return;
			const page: HeldEventPage = await res.json();
			const now = Date.now();
			const paused = new Set(
				page.events
					.filter((e) => e.paused_until && Date.parse(e.paused_until) > now)
					.map((e) => e.contact_id),
			);
			setHeld({
				account: accountId,
				label: paused.size
					? `${paused.size}${page.next_cursor ? "+" : ""}`
					: "",
			});
		} catch {
			// Only a hint: the Held events screen reports failures itself.
		}
	}, [accountId]);
	useEffect(() => {
		refresh();
	}, [refresh, path]);
	return {
		label: held?.account === accountId ? held?.label : undefined,
		refresh,
	};
}

type Props = {
	accounts: Account[];
	account: Account;
	route: Route;
	held?: string;
	language: Language;
	onLanguage: (language: Language) => void;
	onSelect: (id: string) => void;
	onSignOut: () => void;
	t: Texts;
	children: ReactNode;
};

export function Shell({
	accounts,
	account,
	route,
	held,
	language,
	onLanguage,
	onSelect,
	onSignOut,
	t,
	children,
}: Props) {
	const phone = useMedia("(max-width: 760px)");
	const narrow = useMedia("(max-width: 1100px)");
	const [folded, setFolded] = useState(
		() => localStorage.getItem("sidebar") === "folded",
	);
	const compact = !phone && (narrow || folded);
	const extras = (
		<>
			<div className="language-row">
				<Languages aria-hidden="true" />
				<span aria-hidden="true">{t.language}</span>
				<LanguageSwitch language={language} onChange={onLanguage} t={t} />
			</div>
			<button
				className="nav-item"
				onClick={onSignOut}
				title={t.out}
				type="button"
			>
				<LogOut aria-hidden="true" />
				<span>{t.out}</span>
			</button>
		</>
	);
	const items = [
		{
			to: paths.automations,
			icon: Zap,
			label: t.automations,
			current: ["automations", "automation", "activity"].includes(route.name),
		},
		{
			to: paths.held,
			icon: Hand,
			label: phone ? t.held.short : t.held.title,
			current: route.name === "held",
			count: held,
		},
		{
			to: paths.settings,
			icon: Settings2,
			label: t.settings,
			current: route.name === "settings",
		},
	];
	return (
		<div
			className={`app${compact ? " compact" : ""}${route.name === "automation" ? " editing" : ""}`}
		>
			<a className="skip" href="#content">
				{t.skip}
			</a>
			<header className="side">
				<Link aria-label="DMChat" className="brand" to={paths.automations}>
					<Logo />
					<span>DMChat</span>
				</Link>
				<Menu
					className="account-menu"
					label={t.accountMenu.replace("{account}", `@${account.username}`)}
					trigger={
						<>
							<Avatar picture={account.picture} username={account.username} />
							<strong>@{account.username}</strong>
							<ChevronsUpDown aria-hidden="true" />
						</>
					}
				>
					<p className="menu-title">
						{accounts.length > 1 ? t.change : t.onlyAccount}
					</p>
					{accounts.map((a) => (
						<button
							aria-current={a.id === account.id || undefined}
							className="account-option"
							key={a.id}
							onClick={() => onSelect(a.id)}
							type="button"
						>
							<Avatar picture={a.picture} username={a.username} />
							<span>@{a.username}</span>
							{a.id === account.id && <Check aria-hidden="true" />}
						</button>
					))}
					{phone && <div className="menu-extras">{extras}</div>}
				</Menu>
				<nav aria-label={t.navigation}>
					{items.map(({ to, icon: Icon, label, current, count }) => (
						<Link
							aria-current={current ? "page" : undefined}
							className="nav-item"
							key={to}
							title={compact ? label : undefined}
							to={to}
						>
							<Icon aria-hidden="true" />
							<span>{label}</span>
							{count && (
								<span className="count">
									{count}
									<span className="sr-only"> {t.held.pausedNow}</span>
								</span>
							)}
						</Link>
					))}
				</nav>
				{!phone && (
					<div className="side-foot">
						{extras}
						{!narrow && (
							<button
								className="nav-item"
								onClick={() => {
									localStorage.setItem("sidebar", folded ? "open" : "folded");
									setFolded(!folded);
								}}
								title={folded ? t.unfold : t.fold}
								type="button"
							>
								{folded ? (
									<PanelLeftOpen aria-hidden="true" />
								) : (
									<PanelLeftClose aria-hidden="true" />
								)}
								<span>{folded ? t.unfold : t.fold}</span>
							</button>
						)}
					</div>
				)}
			</header>
			<main id="content" tabIndex={-1}>
				{children}
			</main>
		</div>
	);
}
