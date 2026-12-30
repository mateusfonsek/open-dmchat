import {
	type InputHTMLAttributes,
	type ReactNode,
	useEffect,
	useId,
	useRef,
	useState,
} from "react";
import {
	Ban,
	CircleAlert,
	CircleCheck,
	CircleHelp,
	CirclePause,
	CircleX,
	Clock,
	LoaderCircle,
	type LucideIcon,
	PencilLine,
	X,
} from "lucide-react";
import type { AutomationStatus } from "./generated/AutomationStatus";
import type { MessageStatus } from "./generated/MessageStatus";
import type { RunOutcome } from "./generated/RunOutcome";
import type { Texts } from "./i18n";

type State = AutomationStatus | RunOutcome | MessageStatus | "changes";

/** How each state looks. The icon carries it too, never colour alone. */
const STATES: Record<State, [tone: string, icon: LucideIcon]> = {
	active: ["good", CircleCheck],
	inactive: ["quiet", CirclePause],
	draft: ["quiet", PencilLine],
	changes: ["warn", CircleAlert],
	running: ["quiet", LoaderCircle],
	waiting: ["warn", Clock],
	completed: ["good", CircleCheck],
	cancelled: ["quiet", Ban],
	failed: ["bad", CircleX],
	pending: ["quiet", Clock],
	sent: ["good", CircleCheck],
	unknown: ["warn", CircleHelp],
};

export function Badge({
	state,
	children,
}: {
	state: State;
	children: ReactNode;
}) {
	const [tone, Icon] = STATES[state];
	return (
		<span className={`badge ${tone}`}>
			<Icon aria-hidden="true" />
			{children}
		</span>
	);
}

export function Switch(
	props: Omit<InputHTMLAttributes<HTMLInputElement>, "type" | "role">,
) {
	return (
		// biome-ignore lint/a11y/useAriaPropsForRole: a native checkbox exposes its own state
		<input {...props} className="switch" role="switch" type="checkbox" />
	);
}

/** The profile picture, or the initial when there is none or it expired. */
export function Avatar({
	picture,
	username,
}: {
	picture?: string | null;
	username: string;
}) {
	const [expired, setExpired] = useState<string>();
	return picture && expired !== picture ? (
		<img
			alt=""
			className="avatar"
			onError={() => setExpired(picture)}
			referrerPolicy="no-referrer"
			src={picture}
		/>
	) : (
		<span aria-hidden="true" className="avatar">
			{username[0]?.toUpperCase()}
		</span>
	);
}

/** A button that shows a panel of choices, closed by Escape or outside. */
export function Menu({
	label,
	trigger,
	children,
	className = "",
}: {
	label: string;
	trigger: ReactNode;
	children: ReactNode;
	className?: string;
}) {
	const [open, setOpen] = useState(false);
	const root = useRef<HTMLDivElement>(null);
	const button = useRef<HTMLButtonElement>(null);
	const panel = useId();
	useEffect(() => {
		if (!open) return;
		const outside = (event: Event) => {
			if (!root.current?.contains(event.target as Node)) setOpen(false);
		};
		const onEscape = (event: KeyboardEvent) => {
			if (event.key !== "Escape") return;
			setOpen(false);
			button.current?.focus();
		};
		document.addEventListener("pointerdown", outside);
		document.addEventListener("focusin", outside);
		document.addEventListener("keydown", onEscape);
		return () => {
			document.removeEventListener("pointerdown", outside);
			document.removeEventListener("focusin", outside);
			document.removeEventListener("keydown", onEscape);
		};
	}, [open]);
	return (
		<div className={`menu ${className}`} ref={root}>
			<button
				aria-controls={panel}
				aria-expanded={open}
				aria-label={label}
				className="menu-trigger"
				onClick={() => setOpen(!open)}
				ref={button}
				title={label}
				type="button"
			>
				{trigger}
			</button>
			{/* biome-ignore lint/a11y/noStaticElementInteractions lint/a11y/useKeyWithClickEvents: only closes after one of its controls was used */}
			<div
				className="menu-panel"
				hidden={!open}
				id={panel}
				onClick={(event) => {
					if ((event.target as Element).closest("button, a")) setOpen(false);
				}}
			>
				{children}
			</div>
		</div>
	);
}

/** Asks before something that cannot be undone or has a side effect. */
export function ConfirmDialog({
	title,
	children,
	confirm,
	cancel,
	danger,
	busy,
	onConfirm,
	onCancel,
}: {
	title: string;
	children: ReactNode;
	confirm: string;
	cancel: string;
	danger?: boolean;
	busy?: boolean;
	onConfirm: () => void;
	onCancel: () => void;
}) {
	const dialog = useRef<HTMLDialogElement>(null);
	const heading = useId();
	useEffect(() => {
		const element = dialog.current;
		element?.showModal();
		return () => element?.close();
	}, []);
	return (
		<dialog
			aria-labelledby={heading}
			className="dialog"
			onCancel={(event) => {
				event.preventDefault();
				if (!busy) onCancel();
			}}
			ref={dialog}
		>
			<h2 id={heading}>{title}</h2>
			<p>{children}</p>
			<div className="dialog-actions">
				<button
					className="btn"
					disabled={busy}
					onClick={onCancel}
					type="button"
				>
					{cancel}
				</button>
				<button
					className={`btn ${danger ? "danger" : "primary"}`}
					disabled={busy}
					onClick={onConfirm}
					type="button"
				>
					{confirm}
				</button>
			</div>
		</dialog>
	);
}

export type Notice = { text: string; bad?: boolean };

const NOTICE_MS = 6000;

/**
 * The outcome of the last action. Failures stay until dismissed; the region
 * is always present, so screen readers announce what appears in it.
 */
export function Toast({
	notice,
	onClose,
	t,
}: {
	notice?: Notice;
	onClose: () => void;
	t: Texts;
}) {
	const close = useRef(onClose);
	close.current = onClose;
	useEffect(() => {
		if (!notice || notice.bad) return;
		const timer = setTimeout(() => close.current(), NOTICE_MS);
		return () => clearTimeout(timer);
	}, [notice]);
	return (
		<div className="toast-region" role={notice?.bad ? "alert" : "status"}>
			{notice && (
				<div className="toast">
					{notice.bad ? (
						<CircleX aria-hidden="true" />
					) : (
						<CircleCheck aria-hidden="true" />
					)}
					<span>{notice.text}</span>
					<button
						aria-label={t.dismiss}
						className="icon-btn"
						onClick={onClose}
						type="button"
					>
						<X aria-hidden="true" />
					</button>
				</div>
			)}
		</div>
	);
}

/** A request that failed, with a way to try it again. */
export function LoadError({ t, onRetry }: { t: Texts; onRetry: () => void }) {
	return (
		<div className="callout bad" role="alert">
			<CircleX aria-hidden="true" />
			<p>{t.failed}</p>
			<button className="btn" onClick={onRetry} type="button">
				{t.retry}
			</button>
		</div>
	);
}

/** Placeholder rows while a list loads. */
export function Skeleton({ t, rows = 4 }: { t: Texts; rows?: number }) {
	return (
		<div className="skeleton" role="status">
			<span className="sr-only">{t.loading}</span>
			{Array.from({ length: rows }, (_, row) => (
				<div key={row} />
			))}
		</div>
	);
}

/** Whether a media query matches; false where the browser cannot tell. */
export function useMedia(query: string): boolean {
	const [matches, setMatches] = useState(
		() => window.matchMedia?.(query).matches ?? false,
	);
	useEffect(() => {
		const list = window.matchMedia?.(query);
		if (!list) return;
		const update = () => setMatches(list.matches);
		update();
		list.addEventListener("change", update);
		return () => list.removeEventListener("change", update);
	}, [query]);
	return matches;
}
