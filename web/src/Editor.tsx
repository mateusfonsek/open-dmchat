import {
	type ReactNode,
	useCallback,
	useEffect,
	useId,
	useRef,
	useState,
} from "react";
import {
	ArrowLeft,
	Check,
	ChevronDown,
	CircleAlert,
	Ellipsis,
	History,
	Image,
	Lock,
	Pause,
	Pencil,
	Play,
	Plus,
	Trash2,
} from "lucide-react";
import type { Lifecycle } from "./Automations";
import { answersOf, pictureOf, Status, titleOf } from "./automation";
import type { Account } from "./generated/Account";
import type { Automation } from "./generated/Automation";
import type { FieldError } from "./generated/FieldError";
import type { MediaItem } from "./generated/MediaItem";
import type { Language, Texts } from "./i18n";
import { KeywordsInput } from "./KeywordsInput";
import { Preview, type PreviewTab } from "./Preview";
import {
	chars,
	describe,
	errorsFor,
	isLocked,
	LIMITS,
	type LinkAnswers,
	setToggle,
	textLimit,
	validate,
} from "./quickAutomation";
import { Link, paths, useLeaveGuard } from "./router";
import {
	remainingErrors,
	STEPS,
	type Step,
	stepState,
	stepsWith,
} from "./steps";
import { ConfirmDialog, Menu, type Notice, Switch } from "./ui";

/** Matches the API's limit. */
const NAME_CHARS = 80;
/** Posts offered before asking for the rest. */
const FIRST_POSTS = 10;

function Errors({ errors, t }: { errors: FieldError[]; t: Texts }) {
	if (!errors.length) return null;
	return (
		<small className="error">
			{errors.map((e) => describe(e, t.errors)).join(" ")}
		</small>
	);
}

function formatDate(timestamp: string | null, language: Language) {
	if (!timestamp) return "";
	// Graph timestamps end in +0000, which not every engine parses.
	const date = new Date(timestamp.replace(/([+-]\d{2})(\d{2})$/, "$1:$2"));
	return Number.isNaN(date.getTime()) ? "" : date.toLocaleDateString(language);
}

type Props = {
	account: Account;
	automation: Automation;
	/** A request about this automation is under way. */
	busy: boolean;
	onBusy: (busy: boolean) => void;
	posts?: MediaItem[] | null;
	onPostsRetry: () => void;
	onSaved: (automation: Automation) => void;
	onRenamed: (name: string | null) => void;
	onLifecycle: (action: Lifecycle) => void;
	onNotice: (notice?: Notice) => void;
	t: Texts;
	language: Language;
};

export function Editor({
	account,
	automation,
	busy,
	onBusy,
	posts,
	onPostsRetry,
	onSaved,
	onRenamed,
	onLifecycle,
	onNotice,
	t,
	language,
}: Props) {
	const uri = `/api/accounts/${account.id}/automations/${automation.id}`;
	const [answers, setAnswers] = useState(() => answersOf(automation));
	const [toggles, setToggles] = useState(automation.toggles);
	const [errors, setErrors] = useState<FieldError[]>([]);
	const [step, setStep] = useState<Step | undefined>(
		() =>
			stepsWith(validate(answersOf(automation), automation.toggles))[0] ??
			"trigger",
	);
	const [tab, setTab] = useState<PreviewTab>("dm");
	const [view, setView] = useState<"form" | "preview">("form");
	const [leaving, setLeaving] = useState<() => void>();
	// Incremented to move the focus to the first error once it is rendered.
	const [attention, setAttention] = useState(0);
	const form = useRef<HTMLFormElement>(null);
	const formId = useId();
	const [saved, setSaved] = useState(() =>
		JSON.stringify([automation.toggles, automation.answers]),
	);
	const dirty = JSON.stringify([toggles, answers]) !== saved;

	const askToLeave = useCallback(
		(to: string, proceed: () => void) => {
			if (to.startsWith(`${paths.automation(automation.id)}/`)) return true;
			if (to === paths.automation(automation.id)) return true;
			setLeaving(() => proceed);
			return false;
		},
		[automation.id],
	);
	useLeaveGuard(dirty, askToLeave);

	useEffect(() => {
		if (!attention) return;
		const target = form.current?.querySelector<HTMLElement>(
			'.step.open :is([aria-invalid="true"], [data-invalid][tabindex])',
		);
		target?.focus();
	}, [attention]);

	// Opening a step closes another, which may move it out of sight.
	const shownStep = useRef(step);
	useEffect(() => {
		if (shownStep.current === step) return;
		shownStep.current = step;
		const section = form.current?.querySelector(".step.open");
		section?.scrollIntoView?.({ block: "nearest" });
		section?.querySelector("h2")?.scrollIntoView?.({ block: "nearest" });
	}, [step]);

	function change(patch: Partial<LinkAnswers>) {
		const next = { ...answers, ...patch };
		setAnswers(next);
		setErrors(remainingErrors(errors, Object.keys(patch), next, toggles));
	}
	function toggle(name: string, on: boolean) {
		const next = setToggle(toggles, name, on);
		setToggles(next);
		const touched = Object.keys(next).filter((k) => next[k] !== toggles[k]);
		// Turning a part off also settles the errors in its fields.
		const dependent: Record<string, string[]> = {
			public_reply: ["public_reply_variants"],
			welcome_message: ["welcome_text", "welcome_button_title"],
			ask_to_follow: ["follow_text", "follow_button_title"],
		};
		setErrors(
			remainingErrors(
				errors,
				touched.flatMap((k) => [k, ...(dependent[k] ?? [])]),
				answers,
				next,
			),
		);
	}
	function goTo(to: Step) {
		setStep(to);
		setView("form");
		if (to !== "trigger" && (tab === "post" || to !== "public")) setTab("dm");
	}
	function report(found: FieldError[]) {
		setErrors(found);
		const first = stepsWith(found)[0];
		if (first) goTo(first);
		setAttention((n) => n + 1);
	}

	async function submit(publish: boolean) {
		onNotice(undefined);
		const found = validate(answers, toggles);
		if (found.length) {
			report(found);
			return;
		}
		setErrors([]);
		onBusy(true);
		try {
			let res = await fetch(uri, {
				method: "PUT",
				headers: { "content-type": "application/json" },
				body: JSON.stringify({ toggles, answers }),
			});
			if (res.ok && publish) {
				const draft: Automation = await res.json();
				// Publishes exactly the revision just saved; a save from
				// elsewhere in between answers 409 instead.
				res = await fetch(`${uri}/activate`, {
					method: "POST",
					headers: { "content-type": "application/json" },
					body: JSON.stringify({ revision: draft.revision }),
				});
				if (!res.ok) {
					// Saved, though not published.
					onSaved(draft);
					setSaved(JSON.stringify([toggles, answers]));
				}
			}
			if (res.status === 422) {
				report((await res.json()).errors);
				return;
			}
			if (res.status === 409) {
				onNotice({ text: t.conflict, bad: true });
				return;
			}
			if (!res.ok) throw Error();
			onSaved(await res.json());
			setSaved(JSON.stringify([toggles, answers]));
			onNotice({
				text: !publish
					? t.saved
					: automation.status === "draft"
						? t.activated
						: t.published,
			});
		} catch {
			onNotice({ text: t.failed, bad: true });
		} finally {
			onBusy(false);
		}
	}

	const publishable =
		dirty ||
		automation.status === "draft" ||
		automation.has_unpublished_changes;
	const post = posts?.find((p) => p.id === answers.media_id);
	const flagged = stepsWith(errors);
	const summary: Record<Step, string> = {
		trigger: answers.keywords.length
			? answers.keywords.map((k) => `“${k}”`).join(` ${t.trigger.or} `)
			: t.summary.noKeyword,
		public:
			toggles.like_comment && toggles.public_reply
				? t.summary.likeAndReply
				: toggles.like_comment
					? t.likeComment
					: toggles.public_reply
						? t.publicReply
						: t.summary.off,
		welcome: toggles.welcome_message
			? answers.welcome_text || t.preview.noText
			: t.summary.off,
		follow: isLocked(toggles, "ask_to_follow")
			? t.summary.locked
			: toggles.ask_to_follow
				? answers.follow_text || t.preview.noText
				: t.summary.off,
		link: answers.link_text || t.preview.noText,
	};
	const body: Record<Step, ReactNode> = {
		trigger: (
			<TriggerStep
				answers={answers}
				change={(patch) => {
					change(patch);
					if ("media_id" in patch) setTab("post");
					else if ("keywords" in patch && tab === "post") setTab("dm");
				}}
				errors={errors}
				language={language}
				onPostsRetry={onPostsRetry}
				posts={posts}
				t={t}
			/>
		),
		public: (
			<PublicStep
				answers={answers}
				change={change}
				errors={errors}
				t={t}
				toggle={toggle}
				toggles={toggles}
			/>
		),
		welcome: (
			<>
				<ToggleLine
					checked={toggles.welcome_message ?? false}
					errors={errorsFor(errors, "welcome_message")}
					label={t.welcomeToggle}
					onChange={(on) => toggle("welcome_message", on)}
					t={t}
				/>
				{toggles.welcome_message && (
					<>
						<TextField
							errors={errorsFor(errors, "welcome_text")}
							id="welcome_text"
							label={t.welcome}
							limit={LIMITS.buttonTextChars}
							onChange={(welcome_text) => change({ welcome_text })}
							rows={3}
							t={t}
							value={answers.welcome_text ?? ""}
						/>
						<TextField
							errors={errorsFor(errors, "welcome_button_title")}
							id="welcome_button_title"
							label={t.welcomeTitle}
							limit={LIMITS.buttonTitleChars}
							onChange={(welcome_button_title) =>
								change({ welcome_button_title })
							}
							t={t}
							value={answers.welcome_button_title ?? ""}
						/>
					</>
				)}
			</>
		),
		follow: (
			<>
				<ToggleLine
					checked={toggles.ask_to_follow ?? false}
					describedBy="ask_to_follow-hint"
					disabled={isLocked(toggles, "ask_to_follow")}
					errors={errorsFor(errors, "ask_to_follow")}
					label={t.askToFollowToggle}
					onChange={(on) => toggle("ask_to_follow", on)}
					t={t}
				/>
				<div className="hint" id="ask_to_follow-hint">
					<p>
						{isLocked(toggles, "ask_to_follow")
							? t.askToFollowLocked
							: t.askToFollowHint}
					</p>
					{isLocked(toggles, "ask_to_follow") && (
						<button
							className="btn"
							onClick={() => goTo("welcome")}
							type="button"
						>
							{t.goToWelcome}
						</button>
					)}
				</div>
				{toggles.ask_to_follow && (
					<>
						<TextField
							errors={errorsFor(errors, "follow_text")}
							id="follow_text"
							label={t.followText}
							limit={LIMITS.buttonTextChars}
							onChange={(follow_text) => change({ follow_text })}
							rows={3}
							t={t}
							value={answers.follow_text ?? ""}
						/>
						<TextField
							errors={errorsFor(errors, "follow_button_title")}
							id="follow_button_title"
							label={t.followTitle}
							limit={LIMITS.buttonTitleChars}
							onChange={(follow_button_title) =>
								change({ follow_button_title })
							}
							t={t}
							value={answers.follow_button_title ?? ""}
						/>
					</>
				)}
			</>
		),
		link: <LinkStep answers={answers} change={change} errors={errors} t={t} />,
	};
	return (
		<div className={`editor show-${view}`}>
			<header className="editor-head">
				<Link
					aria-label={t.back}
					className="icon-btn"
					title={t.back}
					to={paths.automations}
				>
					<ArrowLeft aria-hidden="true" />
				</Link>
				<div className="editor-title">
					<Name
						automation={automation}
						onNotice={onNotice}
						onRenamed={onRenamed}
						t={t}
						uri={uri}
					/>
					<div className="editor-meta">
						<Status automation={automation} t={t} />
						<span className="save-state">
							{dirty || !automation.draft_saved ? t.unsaved : t.allSaved}
						</span>
					</div>
				</div>
				<Link className="btn wide-only" to={paths.activity(automation.id)}>
					<History aria-hidden="true" />
					{t.activity.title}
				</Link>
				<div className="editor-actions">
					<button className="btn" disabled={busy} form={formId} type="submit">
						{t.save}
					</button>
					{automation.status === "inactive" ? (
						// Publishing never reactivates: reactivate first.
						<button
							className="btn primary"
							disabled={busy}
							onClick={() => onLifecycle("reactivate")}
							title={t.inactiveHint}
							type="button"
						>
							<Play aria-hidden="true" />
							{t.reactivate}
						</button>
					) : (
						<button
							className="btn publish"
							disabled={busy || !publishable}
							onClick={() => submit(true)}
							title={publishable ? undefined : t.nothingToPublish}
							type="button"
						>
							{t.publish}
						</button>
					)}
				</div>
				<Menu
					className="editor-menu"
					label={t.manage}
					trigger={<Ellipsis aria-hidden="true" />}
				>
					<Link className="menu-item" to={paths.activity(automation.id)}>
						<History aria-hidden="true" />
						{t.seeActivity}
					</Link>
					{automation.status === "active" && (
						<button
							className="menu-item"
							disabled={busy}
							onClick={() => onLifecycle("deactivate")}
							type="button"
						>
							<Pause aria-hidden="true" />
							{t.deactivate}
						</button>
					)}
					<button
						className="menu-item danger"
						disabled={busy}
						onClick={() => onLifecycle("delete")}
						type="button"
					>
						<Trash2 aria-hidden="true" />
						{t.delete}
					</button>
				</Menu>
			</header>
			<fieldset className="view-switch segmented">
				<legend className="sr-only">{t.view}</legend>
				{(["form", "preview"] as const).map((name) => (
					<button
						aria-pressed={view === name}
						key={name}
						onClick={() => setView(name)}
						type="button"
					>
						{t.views[name]}
					</button>
				))}
			</fieldset>
			<div className="editor-columns">
				<Preview
					account={account}
					answers={answers}
					onStep={goTo}
					onTab={setTab}
					post={post}
					step={step}
					t={t}
					tab={tab}
					toggles={toggles}
				/>
				<form
					className="steps"
					id={formId}
					noValidate
					onSubmit={(event) => {
						event.preventDefault();
						submit(false);
					}}
					ref={form}
				>
					{automation.status === "inactive" && (
						<p className="callout">{t.inactiveHint}</p>
					)}
					{flagged.length > 0 && (
						<div className="callout bad" role="alert">
							<CircleAlert aria-hidden="true" />
							<div>
								<p>{t.fix}</p>
								<ul>
									{flagged.map((name) => (
										<li key={name}>
											<button
												onClick={() => {
													goTo(name);
													setAttention((n) => n + 1);
												}}
												type="button"
											>
												{STEPS.indexOf(name) + 1}. {t.steps[name]}
											</button>
										</li>
									))}
								</ul>
							</div>
						</div>
					)}
					{step && (
						<p className="progress">
							{t.progress
								.replace("{number}", String(STEPS.indexOf(step) + 1))
								.replace("{total}", String(STEPS.length))}
						</p>
					)}
					{STEPS.map((name, index) => {
						const state = stepState(name, answers, toggles, errors);
						const open = step === name;
						const next = STEPS[index + 1];
						return (
							<section
								className={`step ${state}${open ? " open" : ""}`}
								key={name}
							>
								<h2>
									<button
										aria-controls={`${formId}-${name}`}
										aria-expanded={open}
										id={`${formId}-${name}-title`}
										onClick={() => (open ? setStep(undefined) : goTo(name))}
										type="button"
									>
										<span className="step-number">
											{index + 1}
											{state === "done" && (
												<span className="step-mark">
													<Check aria-hidden="true" />
												</span>
											)}
											{state === "error" && (
												<span className="step-mark">!</span>
											)}
										</span>
										<span className="step-title">
											{t.steps[name]}
											<span className="sr-only">, {t.stepStates[state]}</span>
											{!open && (
												<span className="step-summary">{summary[name]}</span>
											)}
										</span>
										{state === "locked" && <Lock aria-hidden="true" />}
										<ChevronDown aria-hidden="true" className="chevron" />
									</button>
								</h2>
								<fieldset
									aria-labelledby={`${formId}-${name}-title`}
									disabled={busy}
									hidden={!open}
									id={`${formId}-${name}`}
								>
									{body[name]}
									{next && (
										<button
											className="btn step-next"
											onClick={() => goTo(next)}
											type="button"
										>
											{t.nextStep.replace("{step}", t.steps[next])}
										</button>
									)}
								</fieldset>
							</section>
						);
					})}
				</form>
			</div>
			{leaving && (
				<ConfirmDialog
					cancel={t.leave.stay}
					confirm={t.leave.confirm}
					danger
					onCancel={() => setLeaving(undefined)}
					onConfirm={leaving}
					title={t.leave.title}
				>
					{t.leave.body}
				</ConfirmDialog>
			)}
		</div>
	);
}

/** The automation's name, saved on its own when the field is left. */
function Name({
	automation,
	uri,
	onRenamed,
	onNotice,
	t,
}: {
	automation: Automation;
	uri: string;
	onRenamed: (name: string | null) => void;
	onNotice: (notice?: Notice) => void;
	t: Texts;
}) {
	const [name, setName] = useState(automation.name ?? "");
	const cancelled = useRef(false);
	async function save() {
		if (cancelled.current) {
			cancelled.current = false;
			return;
		}
		if (name.trim() === (automation.name ?? "")) {
			setName(automation.name ?? "");
			return;
		}
		try {
			const res = await fetch(uri, {
				method: "PATCH",
				headers: { "content-type": "application/json" },
				body: JSON.stringify({ name }),
			});
			if (!res.ok) throw Error();
			const renamed: Automation = await res.json();
			setName(renamed.name ?? "");
			onRenamed(renamed.name);
			onNotice({ text: t.renamed });
		} catch {
			onNotice({ text: t.renameFailed, bad: true });
		}
	}
	const placeholder = titleOf({ ...automation, name: null }, t);
	return (
		<h1 className="name">
			<input
				aria-label={t.name}
				maxLength={NAME_CHARS}
				onBlur={save}
				onChange={(event) => setName(event.target.value)}
				onKeyDown={(event) => {
					if (event.key === "Enter") event.currentTarget.blur();
					if (event.key === "Escape") {
						cancelled.current = true;
						setName(automation.name ?? "");
						event.currentTarget.blur();
					}
				}}
				placeholder={placeholder}
				size={Math.max(8, Math.min(40, chars(name || placeholder)))}
				value={name}
			/>
			<Pencil aria-hidden="true" />
		</h1>
	);
}

function ToggleLine({
	label,
	checked,
	disabled,
	describedBy,
	errors,
	onChange,
	t,
}: {
	label: string;
	checked: boolean;
	disabled?: boolean;
	describedBy?: string;
	errors: FieldError[];
	onChange: (on: boolean) => void;
	t: Texts;
}) {
	const id = useId();
	return (
		<div className="field">
			<label className="toggle-line" htmlFor={id}>
				<span>{label}</span>
				<Switch
					id={id}
					aria-describedby={describedBy}
					aria-invalid={errors.length > 0}
					checked={checked}
					disabled={disabled}
					onChange={(event) => onChange(event.target.checked)}
				/>
			</label>
			<Errors errors={errors} t={t} />
		</div>
	);
}

/** A text with its length limit always in sight. */
function TextField({
	id,
	label,
	value,
	limit,
	used = chars(value),
	rows,
	errors,
	onChange,
	t,
}: {
	id: string;
	label: string;
	value: string;
	limit: number;
	used?: number;
	rows?: number;
	errors: FieldError[];
	onChange: (value: string) => void;
	t: Texts;
}) {
	const shared = {
		id,
		value,
		className: "input",
		"aria-invalid": errors.length > 0,
		"aria-describedby": `${id}-count`,
	};
	return (
		<div className="field">
			<div className="label-line">
				<label htmlFor={id}>{label}</label>
				<small
					className={used > limit ? "error" : undefined}
					id={`${id}-count`}
				>
					{used}/{limit}
				</small>
			</div>
			{rows ? (
				<textarea
					{...shared}
					onChange={(event) => onChange(event.target.value)}
					rows={rows}
				/>
			) : (
				<input {...shared} onChange={(event) => onChange(event.target.value)} />
			)}
			<Errors errors={errors} t={t} />
		</div>
	);
}

type StepProps = {
	answers: LinkAnswers;
	change: (patch: Partial<LinkAnswers>) => void;
	errors: FieldError[];
	t: Texts;
};

function TriggerStep({
	answers,
	change,
	errors,
	posts,
	onPostsRetry,
	t,
	language,
}: StepProps & {
	posts?: MediaItem[] | null;
	onPostsRetry: () => void;
	language: Language;
}) {
	const [all, setAll] = useState(false);
	const chosen = posts?.findIndex((p) => p.id === answers.media_id) ?? -1;
	const shown =
		all || chosen >= FIRST_POSTS ? posts : posts?.slice(0, FIRST_POSTS);
	const invalidItems = (field: string) =>
		errors.flatMap((e) =>
			e.field === field && e.index !== null ? [e.index] : [],
		);
	const mediaErrors = errorsFor(errors, "media_id");
	return (
		<>
			<div className="field">
				<div className="segmented" role="radiogroup" aria-label={t.whichPost}>
					{(["specific", "any"] as const).map((scope) => (
						<label key={scope}>
							<input
								checked={answers.post_scope === scope}
								name="post_scope"
								onChange={() =>
									change({
										post_scope: scope,
										media_id: scope === "any" ? null : answers.media_id,
									})
								}
								type="radio"
							/>
							{scope === "any" ? t.anyPost : t.specificPost}
						</label>
					))}
				</div>
				<Errors errors={errorsFor(errors, "post_scope")} t={t} />
				{answers.post_scope === "specific" && (
					<>
						{posts === undefined ? (
							<div className="posts loading" role="status">
								<span className="sr-only">{t.postsLoading}</span>
								{Array.from({ length: 5 }, (_, i) => (
									<div key={i} />
								))}
							</div>
						) : posts === null ? (
							<div className="callout bad" role="alert">
								<CircleAlert aria-hidden="true" />
								<p>{t.postsFailed}</p>
								<button className="btn" onClick={onPostsRetry} type="button">
									{t.retry}
								</button>
							</div>
						) : posts.length === 0 ? (
							<p className="hint">{t.noPosts}</p>
						) : (
							<fieldset
								className="posts"
								data-invalid={mediaErrors.length > 0 || undefined}
								tabIndex={-1}
							>
								<legend className="sr-only">{t.choosePost}</legend>
								{shown?.map((post) => {
									const picture = pictureOf(post);
									const picked = answers.media_id === post.id;
									return (
										<button
											aria-pressed={picked}
											key={post.id}
											onClick={() => change({ media_id: post.id })}
											type="button"
										>
											<span className="post-thumb">
												{picture ? (
													<img
														alt=""
														loading="lazy"
														referrerPolicy="no-referrer"
														src={picture}
													/>
												) : (
													<Image aria-hidden="true" />
												)}
												{picked && (
													<span className="picked">
														<Check aria-hidden="true" />
													</span>
												)}
											</span>
											<span className="post-name">
												{post.caption || t.noCaption}
											</span>
											<time>{formatDate(post.timestamp, language)}</time>
										</button>
									);
								})}
							</fieldset>
						)}
						{posts && shown && shown.length < posts.length && (
							<button
								className="btn"
								onClick={() => setAll(true)}
								type="button"
							>
								{t.morePosts}
							</button>
						)}
						{posts && answers.media_id && chosen < 0 && (
							<p className="hint">{t.olderPost}</p>
						)}
						<Errors errors={mediaErrors} t={t} />
					</>
				)}
			</div>
			<div className="field">
				<label htmlFor="keywords">{t.keywords}</label>
				<KeywordsInput
					describedBy="keywords-hint"
					id="keywords"
					invalid={errors.some((e) => e.field === "keywords")}
					invalidItems={invalidItems("keywords")}
					onChange={(keywords) => change({ keywords })}
					placeholder={t.keywordsPlaceholder}
					removeLabel={t.removeKeyword}
					value={answers.keywords}
				/>
				<small id="keywords-hint">{t.keywordsHint}</small>
				<Errors errors={errors.filter((e) => e.field === "keywords")} t={t} />
			</div>
			<div className="field">
				<label htmlFor="exclude_keywords">{t.excludeKeywords}</label>
				<KeywordsInput
					describedBy="exclude-hint"
					id="exclude_keywords"
					invalid={errors.some((e) => e.field === "exclude_keywords")}
					invalidItems={invalidItems("exclude_keywords")}
					onChange={(exclude_keywords) => change({ exclude_keywords })}
					placeholder={t.excludePlaceholder}
					removeLabel={t.removeKeyword}
					value={answers.exclude_keywords ?? []}
				/>
				<small id="exclude-hint">{t.excludeHint}</small>
				<Errors
					errors={errors.filter((e) => e.field === "exclude_keywords")}
					t={t}
				/>
			</div>
			<ToggleLine
				checked={answers.include_replies ?? false}
				errors={errorsFor(errors, "include_replies")}
				label={t.includeReplies}
				onChange={(include_replies) => change({ include_replies })}
				t={t}
			/>
		</>
	);
}

function PublicStep({
	answers,
	change,
	errors,
	toggles,
	toggle,
	t,
}: StepProps & {
	toggles: Record<string, boolean>;
	toggle: (name: string, on: boolean) => void;
}) {
	const variants = answers.public_reply_variants ?? [];
	// Stable keys for rows that can be removed in any order.
	const nextKey = useRef(variants.length);
	const [keys, setKeys] = useState(() => variants.map((_, i) => i));
	return (
		<>
			<ToggleLine
				checked={toggles.like_comment ?? false}
				errors={errorsFor(errors, "like_comment")}
				label={t.likeComment}
				onChange={(on) => toggle("like_comment", on)}
				t={t}
			/>
			<ToggleLine
				checked={toggles.public_reply ?? false}
				errors={errorsFor(errors, "public_reply")}
				label={t.publicReply}
				onChange={(on) => toggle("public_reply", on)}
				t={t}
			/>
			{toggles.public_reply && (
				<div className="field">
					<p className="hint">{t.variantsHint}</p>
					<Errors errors={errorsFor(errors, "public_reply_variants")} t={t} />
					{variants.map((variant, index) => {
						const found = errorsFor(errors, "public_reply_variants", index);
						return (
							<div className="item-row" key={keys[index]}>
								<div className="field">
									<label htmlFor={`variant-${keys[index]}`}>
										{t.variant} {index + 1}
									</label>
									<textarea
										aria-invalid={found.length > 0}
										className="input"
										id={`variant-${keys[index]}`}
										onChange={(event) =>
											change({
												public_reply_variants: variants.map((v, i) =>
													i === index ? event.target.value : v,
												),
											})
										}
										rows={1}
										value={variant}
									/>
									<Errors errors={found} t={t} />
								</div>
								<button
									aria-label={`${t.removeVariant} ${index + 1}`}
									className="icon-btn"
									disabled={variants.length <= 1}
									onClick={() => {
										setKeys(keys.filter((_, i) => i !== index));
										change({
											public_reply_variants: variants.filter(
												(_, i) => i !== index,
											),
										});
									}}
									title={t.removeVariant}
									type="button"
								>
									<Trash2 aria-hidden="true" />
								</button>
							</div>
						);
					})}
					{variants.length < LIMITS.replyVariants && (
						<button
							className="btn"
							onClick={() => {
								setKeys([...keys, nextKey.current++]);
								change({ public_reply_variants: [...variants, ""] });
							}}
							type="button"
						>
							<Plus aria-hidden="true" />
							{t.addVariant}
						</button>
					)}
				</div>
			)}
		</>
	);
}

function LinkStep({ answers, change, errors, t }: StepProps) {
	const text = textLimit(answers);
	const buttons = answers.link_buttons;
	const nextKey = useRef(buttons.length);
	const [keys, setKeys] = useState(() => buttons.map((_, i) => i));
	const setButton = (index: number, patch: Partial<(typeof buttons)[0]>) =>
		change({
			link_buttons: buttons.map((b, i) =>
				i === index ? { ...b, ...patch } : b,
			),
		});
	return (
		<>
			<TextField
				errors={errorsFor(errors, "link_text")}
				id="link_text"
				label={t.linkText}
				limit={text.limit}
				onChange={(link_text) => change({ link_text })}
				rows={4}
				t={t}
				used={text.used}
				value={answers.link_text}
			/>
			{buttons.map((button, index) => {
				const title = errorsFor(errors, "link_buttons", index, "title");
				const url = errorsFor(errors, "link_buttons", index, "url");
				const key = keys[index];
				return (
					<div className="item-row link-row" key={key}>
						<div className="field">
							<div className="label-line">
								<label htmlFor={`button-title-${key}`}>{t.buttonTitle}</label>
								<small
									className={
										chars(button.title) > LIMITS.buttonTitleChars
											? "error"
											: undefined
									}
								>
									{chars(button.title)}/{LIMITS.buttonTitleChars}
								</small>
							</div>
							<input
								aria-invalid={title.length > 0}
								className="input"
								id={`button-title-${key}`}
								onChange={(event) =>
									setButton(index, { title: event.target.value })
								}
								value={button.title}
							/>
							<Errors errors={title} t={t} />
						</div>
						<div className="field">
							<label htmlFor={`button-url-${key}`}>{t.buttonUrl}</label>
							<input
								aria-invalid={url.length > 0}
								className="input"
								id={`button-url-${key}`}
								inputMode="url"
								onChange={(event) =>
									setButton(index, { url: event.target.value })
								}
								placeholder="https://example.com"
								type="url"
								value={button.url}
							/>
							<Errors errors={url} t={t} />
						</div>
						<button
							aria-label={`${t.removeButton} ${index + 1}`}
							className="icon-btn"
							disabled={buttons.length <= 1}
							onClick={() => {
								setKeys(keys.filter((_, i) => i !== index));
								change({
									link_buttons: buttons.filter((_, i) => i !== index),
								});
							}}
							title={t.removeButton}
							type="button"
						>
							<Trash2 aria-hidden="true" />
						</button>
					</div>
				);
			})}
			<Errors errors={errorsFor(errors, "link_buttons")} t={t} />
			{buttons.length < LIMITS.buttons && (
				<button
					className="btn"
					onClick={() => {
						setKeys([...keys, nextKey.current++]);
						change({ link_buttons: [...buttons, { title: "", url: "" }] });
					}}
					type="button"
				>
					<Plus aria-hidden="true" />
					{t.addButton}
				</button>
			)}
		</>
	);
}
