import {
	type AnchorHTMLAttributes,
	type MouseEvent,
	useEffect,
	useSyncExternalStore,
} from "react";

export type Route =
	| { name: "login" | "accounts" | "automations" | "held" | "settings" }
	| { name: "automation"; id: string }
	| { name: "activity"; id: string; run?: string }
	| { name: "unknown" };

/** Where the app is served from: empty at the root of a domain. */
const BASE = import.meta.env.BASE_URL.replace(/\/$/, "");

export const paths = {
	login: `${BASE}/login`,
	accounts: `${BASE}/accounts`,
	automations: `${BASE}/automations`,
	held: `${BASE}/held`,
	settings: `${BASE}/settings`,
	automation: (id: string) => `${BASE}/automations/${id}`,
	activity: (id: string, run?: string) =>
		`${BASE}/automations/${id}/activity${run ? `/${run}` : ""}`,
};

export function parseRoute(path: string): Route {
	const [first, id, section, run, ...rest] = path
		.slice(path.startsWith(BASE) ? BASE.length : 0)
		.split("/")
		.filter(Boolean);
	if (!id)
		return first === "login" ||
			first === "accounts" ||
			first === "automations" ||
			first === "held" ||
			first === "settings"
			? { name: first }
			: { name: "unknown" };
	if (first !== "automations" || rest.length) return { name: "unknown" };
	if (!section) return { name: "automation", id };
	return section === "activity"
		? { name: "activity", id, run }
		: { name: "unknown" };
}

/**
 * Asked before leaving the current path. Answers whether to go on now; if
 * not, it may call `proceed` later.
 */
type Guard = (to: string, proceed: () => void) => boolean;

let guard: Guard | undefined;
let current = location.pathname;
const listeners = new Set<() => void>();

function changed() {
	current = location.pathname;
	for (const listener of listeners) listener();
}

function go(to: string, replace = false) {
	history[replace ? "replaceState" : "pushState"](null, "", to);
	window.scrollTo(0, 0);
	changed();
}

/** `force` skips the guard, for when there is nothing left to lose. */
export function navigate(
	to: string,
	options: { replace?: boolean; force?: boolean } = {},
) {
	const proceed = () => go(to, options.replace);
	if (to === location.pathname) return;
	if (guard && !options.force && !guard(to, proceed)) return;
	proceed();
}

function onPopState() {
	const to = location.pathname;
	if (guard && !guard(to, () => go(to))) {
		// The browser already moved: put the guarded page back.
		history.pushState(null, "", current);
		return;
	}
	changed();
}

function subscribe(listener: () => void) {
	if (!listeners.size) window.addEventListener("popstate", onPopState);
	listeners.add(listener);
	return () => {
		listeners.delete(listener);
		if (!listeners.size) window.removeEventListener("popstate", onPopState);
	};
}

export function useRoute(): Route {
	return parseRoute(useSyncExternalStore(subscribe, () => location.pathname));
}

/** Installs a guard while `active`; it also covers closing the tab. */
export function useLeaveGuard(active: boolean, ask: Guard) {
	useEffect(() => {
		if (!active) return;
		const warn = (event: BeforeUnloadEvent) => event.preventDefault();
		guard = ask;
		window.addEventListener("beforeunload", warn);
		return () => {
			guard = undefined;
			window.removeEventListener("beforeunload", warn);
		};
	}, [active, ask]);
}

type LinkProps = AnchorHTMLAttributes<HTMLAnchorElement> & { to: string };

/** A real link that changes the route without reloading the page. */
export function Link({ to, onClick, ...rest }: LinkProps) {
	return (
		<a
			{...rest}
			href={to}
			onClick={(event: MouseEvent<HTMLAnchorElement>) => {
				onClick?.(event);
				const newTab =
					event.metaKey || event.ctrlKey || event.shiftKey || event.altKey;
				if (event.defaultPrevented || newTab || event.button !== 0) return;
				event.preventDefault();
				navigate(to);
			}}
		/>
	);
}
