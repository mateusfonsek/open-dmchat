import { useEffect, useRef, useState } from "react";
import {
	ArrowLeft,
	Check,
	History,
	Image,
	Link2,
	Pause,
	Play,
	Plus,
	Trash2,
	Workflow,
	Zap,
} from "lucide-react";
import { Activity } from "./Activity";
import type { Automation } from "./generated/Automation";
import type { FieldError } from "./generated/FieldError";
import type { MediaItem } from "./generated/MediaItem";
import { HeldEvents } from "./HeldEvents";
import type { Language, Texts } from "./i18n";
import {
	describe,
	errorsFor,
	chars,
	isLocked,
	LIMITS,
	type LinkAnswers,
	parseKeywords,
	setToggle,
	textLimit,
	validate,
} from "./quickAutomation";

const TEMPLATE = "comment-to-dm-link";

type Props = { accountId: string; t: Texts; language: Language };

/** The Account's automations, and the Quick Automation editor. */
export function Automations({ accountId, t, language }: Props) {
	const base = `/api/accounts/${accountId}/automations`;
	const [list, setList] = useState<Automation[]>();
	const [open, setOpen] = useState<Automation>();
	const [activity, setActivity] = useState<Automation>();
	const [held, setHeld] = useState(false);
	const [failed, setFailed] = useState(false);
	const [notice, setNotice] = useState<string>();
	const [posts, setPosts] = useState<MediaItem[]>();
	const needsPosts = !!list?.some((a) => scopeOf(a).scope === "specific");
	useEffect(() => {
		let current = true;
		fetch(base)
			.then((res) => (res.ok ? res.json() : Promise.reject()))
			.then((data: Automation[]) => current && setList(data))
			.catch(() => current && setFailed(true));
		return () => {
			current = false;
		};
	}, [base]);
	// Captions for automations on one post; the list works without them.
	useEffect(() => {
		if (!needsPosts) return;
		let current = true;
		fetch(`/api/accounts/${accountId}/media`)
			.then((res) => (res.ok ? res.json() : Promise.reject()))
			.then((data: MediaItem[]) => current && setPosts(data))
			.catch(() => {});
		return () => {
			current = false;
		};
	}, [accountId, needsPosts]);
	async function create() {
		setNotice(undefined);
		try {
			const res = await fetch(base, {
				method: "POST",
				headers: { "content-type": "application/json" },
				body: JSON.stringify({ template_id: TEMPLATE, language }),
			});
			if (!res.ok) throw Error();
			const created: Automation = await res.json();
			setList((items) => [created, ...(items ?? [])]);
			setOpen(created);
		} catch {
			setFailed(true);
		}
	}
	function update(saved: Automation) {
		setOpen(saved);
		setList((items) => items?.map((a) => (a.id === saved.id ? saved : a)));
	}
	function deleted(id: string) {
		setOpen(undefined);
		setList((items) => items?.filter((a) => a.id !== id));
		setNotice(t.deleted);
	}
	function postLabel(automation: Automation) {
		const { scope, mediaId } = scopeOf(automation);
		if (scope === "any") return t.anyPost;
		if (!mediaId) return t.onePost;
		const caption = posts?.find((p) => p.id === mediaId)?.caption;
		return caption || t.post.replace("{id}", mediaId);
	}
	const activityView = activity && (
		<Activity
			accountId={accountId}
			automationId={activity.id}
			key={activity.id}
			backLabel={open ? t.templateName : t.back}
			onBack={() => setActivity(undefined)}
			t={t}
			language={language}
		/>
	);
	if (open)
		// The editor stays mounted while its Activity is open, so unsaved
		// edits are still there on the way back.
		return (
			<>
				<div hidden={!!activity}>
					<Editor
						accountId={accountId}
						automation={open}
						key={open.id}
						onBack={() => setOpen(undefined)}
						onActivity={() => setActivity(open)}
						onSaved={update}
						onDeleted={deleted}
						t={t}
						language={language}
					/>
				</div>
				{activityView}
			</>
		);
	if (activityView) return activityView;
	if (held)
		return (
			<HeldEvents
				accountId={accountId}
				onBack={() => setHeld(false)}
				t={t}
				language={language}
			/>
		);
	return (
		<>
			<div className="heading">
				<h1>{t.automations}</h1>
				<button
					className="activity-link"
					type="button"
					onClick={() => {
						setNotice(undefined);
						setHeld(true);
					}}
				>
					<History size={17} />
					{t.held.title}
				</button>
				<button className="primary" type="button" onClick={create}>
					<Plus size={18} />
					{t.newAutomation}
				</button>
			</div>
			{failed && <p role="alert">{t.failed}</p>}
			{notice && <p role="status">{notice}</p>}
			{list === undefined && !failed ? (
				<p role="status">{t.loading}</p>
			) : list?.length ? (
				<ul className="automations">
					{list.map((a) => (
						<li key={a.id}>
							<button
								className="row"
								type="button"
								onClick={() => {
									setNotice(undefined);
									setOpen(a);
								}}
							>
								<Zap size={20} />
								<strong>{t.templateName}</strong>
								<span className="details">
									<Keywords automation={a} t={t} />
									<span>{postLabel(a)}</span>
								</span>
								<Status automation={a} t={t} />
							</button>
							<button
								className="activity-link"
								type="button"
								onClick={() => setActivity(a)}
							>
								<History size={17} />
								{t.activity.open}
							</button>
						</li>
					))}
				</ul>
			) : (
				!failed && (
					<div className="empty">
						<Workflow size={36} />
						{t.none}
					</div>
				)
			)}
		</>
	);
}

function formatDate(timestamp: string | null, language: Language) {
	if (!timestamp) return "";
	// Graph timestamps end in +0000, which not every engine parses.
	const date = new Date(timestamp.replace(/([+-]\d{2})(\d{2})$/, "$1:$2"));
	return Number.isNaN(date.getTime()) ? "" : date.toLocaleDateString(language);
}

/**
 * The post scope that matters for the list: what is published for live
 * automations (the draft may differ), the saved form for drafts.
 */
function scopeOf(automation: Automation): {
	scope: "specific" | "any";
	mediaId: string | null;
} {
	if (automation.status !== "draft" && automation.live_post_scope)
		return {
			scope: automation.live_post_scope,
			mediaId: automation.live_media_id,
		};
	const answers = automation.answers as LinkAnswers;
	return { scope: answers.post_scope, mediaId: answers.media_id };
}

/**
 * The saved form's keywords, which tell automations of one template apart. The
 * API does not expose the published ones, so with unpublished changes these
 * may be newer than what matches.
 */
function Keywords({ automation, t }: { automation: Automation; t: Texts }) {
	const keywords = (automation.answers as LinkAnswers).keywords.join(", ");
	if (!keywords) return null;
	return (
		<span title={keywords}>
			{t.keywords}: {keywords}
		</span>
	);
}

/** The status badge, plus "unpublished changes" once something is live. */
function Status({ automation, t }: { automation: Automation; t: Texts }) {
	return (
		<span className="badges">
			{automation.status !== "draft" && automation.has_unpublished_changes && (
				<span className="badge changes">{t.unpublished}</span>
			)}
			<span className={`badge ${automation.status}`}>
				{t.status[automation.status]}
			</span>
		</span>
	);
}

function Errors({ errors, t }: { errors: FieldError[]; t: Texts }) {
	if (!errors.length) return null;
	return (
		<small className="error">
			{errors.map((e) => describe(e, t.errors)).join(" ")}
		</small>
	);
}

type EditorProps = Props & {
	automation: Automation;
	onBack: () => void;
	onActivity: () => void;
	onSaved: (a: Automation) => void;
	onDeleted: (id: string) => void;
};

function Editor({
	accountId,
	automation,
	onBack,
	onActivity,
	onSaved,
	onDeleted,
	t,
	language,
}: EditorProps) {
	const [answers, setAnswers] = useState(
		() => automation.answers as LinkAnswers,
	);
	const [keywords, setKeywords] = useState(() =>
		(automation.answers as LinkAnswers).keywords.join(", "),
	);
	const [toggles, setToggles] = useState(automation.toggles);
	const [excluded, setExcluded] = useState(
		() => answers.exclude_keywords?.join(", ") ?? "",
	);
	const variants = answers.public_reply_variants ?? [];
	// Stable React keys for the button rows, which can be removed in any order.
	const nextKey = useRef(0);
	const [variantKeys, setVariantKeys] = useState(() =>
		variants.map(() => nextKey.current++),
	);
	const [buttonKeys, setButtonKeys] = useState(() =>
		(automation.answers as LinkAnswers).link_buttons.map(
			() => nextKey.current++,
		),
	);
	const [errors, setErrors] = useState<FieldError[]>([]);
	const [notice, setNotice] = useState<string>();
	const [busy, setBusy] = useState(false);
	const [confirming, setConfirming] = useState(false);
	const [posts, setPosts] = useState<MediaItem[] | null>();
	useEffect(() => {
		let current = true;
		fetch(`/api/accounts/${accountId}/media`)
			.then((res) => (res.ok ? res.json() : Promise.reject()))
			.then((data: MediaItem[]) => current && setPosts(data))
			.catch(() => current && setPosts(null));
		return () => {
			current = false;
		};
	}, [accountId]);

	const change = (patch: Partial<LinkAnswers>) => {
		setAnswers((a) => ({ ...a, ...patch }));
		setNotice(undefined);
	};
	const setButton = (
		index: number,
		patch: Partial<LinkAnswers["link_buttons"][0]>,
	) =>
		change({
			link_buttons: answers.link_buttons.map((b, i) =>
				i === index ? { ...b, ...patch } : b,
			),
		});

	async function submit(activate: boolean) {
		const found = validate(answers, toggles);
		setErrors(found);
		if (found.length) {
			setNotice(t.fix);
			return;
		}
		setBusy(true);
		try {
			const uri = `/api/accounts/${accountId}/automations/${automation.id}`;
			let res = await fetch(uri, {
				method: "PUT",
				headers: { "content-type": "application/json" },
				body: JSON.stringify({ toggles, answers }),
			});
			if (res.ok && activate) {
				const saved: Automation = await res.json();
				// Publishes exactly the revision just saved; a save from
				// elsewhere in between answers 409 instead.
				res = await fetch(`${uri}/activate`, {
					method: "POST",
					headers: { "content-type": "application/json" },
					body: JSON.stringify({ revision: saved.revision }),
				});
			}
			if (res.status === 422) {
				setErrors((await res.json()).errors);
				setNotice(t.fix);
				return;
			}
			if (res.status === 409) {
				setNotice(t.conflict);
				return;
			}
			if (!res.ok) throw Error();
			onSaved(await res.json());
			setNotice(
				!activate
					? t.saved
					: automation.status === "draft"
						? t.activated
						: t.published,
			);
		} catch {
			setNotice(t.failed);
		} finally {
			setBusy(false);
		}
	}

	/** Deactivate, reactivate or (confirmed) delete. */
	async function lifecycle(action: "deactivate" | "reactivate" | "delete") {
		setBusy(true);
		setNotice(undefined);
		try {
			const uri = `/api/accounts/${accountId}/automations/${automation.id}`;
			const res =
				action === "delete"
					? await fetch(uri, { method: "DELETE" })
					: await fetch(`${uri}/${action}`, { method: "POST" });
			if (res.status === 409) {
				setNotice(t.conflict);
				return;
			}
			if (!res.ok) throw Error();
			if (action === "delete") {
				onDeleted(automation.id);
				return;
			}
			onSaved(await res.json());
			setNotice(action === "deactivate" ? t.deactivated : t.activated);
		} catch {
			setNotice(t.failed);
		} finally {
			setBusy(false);
			setConfirming(false);
		}
	}

	const text = textLimit(answers);
	return (
		<form
			className="editor"
			noValidate
			onSubmit={(e) => {
				e.preventDefault();
				submit(false);
			}}
		>
			<button className="back" type="button" onClick={onBack}>
				<ArrowLeft size={17} />
				{t.back}
			</button>
			<div className="heading">
				<h1>{t.templateName}</h1>
				<div className="meta">
					<Status automation={automation} t={t} />
					<button className="activity-link" type="button" onClick={onActivity}>
						<History size={17} />
						{t.activity.open}
					</button>
				</div>
			</div>
			<p>{t.templateHint}</p>

			<fieldset disabled={busy}>
				<legend>{t.whenComment}</legend>
				<div className="choices">
					{(["specific", "any"] as const).map((scope) => (
						<label key={scope}>
							<input
								type="radio"
								name="post_scope"
								checked={answers.post_scope === scope}
								onChange={() =>
									change({
										post_scope: scope,
										media_id: scope === "any" ? null : answers.media_id,
									})
								}
							/>
							{scope === "any" ? t.anyPost : t.specificPost}
						</label>
					))}
				</div>
				<Errors errors={errorsFor(errors, "post_scope")} t={t} />
				{answers.post_scope === "specific" && (
					<>
						{posts === undefined ? (
							<p role="status">{t.postsLoading}</p>
						) : posts === null ? (
							<p role="alert">{t.postsFailed}</p>
						) : posts.length === 0 ? (
							<p>{t.noPosts}</p>
						) : (
							<div className="posts">
								{posts.map((post) => {
									const picture =
										post.thumbnail_url ??
										(post.media_type === "VIDEO" ? null : post.media_url);
									return (
										<button
											type="button"
											key={post.id}
											aria-pressed={answers.media_id === post.id}
											onClick={() => change({ media_id: post.id })}
										>
											{picture ? (
												<img
													alt=""
													referrerPolicy="no-referrer"
													src={picture}
												/>
											) : (
												<span className="thumb">
													<Image size={22} />
												</span>
											)}
											<span className="caption">
												{post.caption || t.noCaption}
											</span>
											<time>{formatDate(post.timestamp, language)}</time>
											{answers.media_id === post.id && (
												<Check className="picked" size={18} />
											)}
										</button>
									);
								})}
							</div>
						)}
						<Errors errors={errorsFor(errors, "media_id")} t={t} />
					</>
				)}
				<div className="field">
					<label className="stack" htmlFor="keywords">
						{t.keywords}
					</label>
					<input
						id="keywords"
						aria-describedby="keywords-hint"
						aria-invalid={errors.some((e) => e.field === "keywords")}
						value={keywords}
						placeholder={t.keywordsPlaceholder}
						onChange={(e) => {
							setKeywords(e.target.value);
							change({ keywords: parseKeywords(e.target.value) });
						}}
					/>
					<small id="keywords-hint">{t.keywordsHint}</small>
					<Errors errors={errors.filter((e) => e.field === "keywords")} t={t} />
				</div>
				<div className="field">
					<label className="stack" htmlFor="exclude_keywords">
						{t.excludeKeywords}
					</label>
					<input
						id="exclude_keywords"
						aria-describedby="exclude-hint"
						value={excluded}
						aria-invalid={errors.some((e) => e.field === "exclude_keywords")}
						onChange={(e) => {
							setExcluded(e.target.value);
							change({ exclude_keywords: parseKeywords(e.target.value) });
						}}
					/>
					<small id="exclude-hint">{t.excludeHint}</small>
					<Errors
						errors={errors.filter((e) => e.field === "exclude_keywords")}
						t={t}
					/>
				</div>
				<div className="choices">
					<label>
						<input
							type="checkbox"
							checked={answers.include_replies ?? false}
							onChange={(e) => change({ include_replies: e.target.checked })}
						/>
						{t.includeReplies}
						<Errors errors={errorsFor(errors, "include_replies")} t={t} />
					</label>
				</div>
			</fieldset>

			<fieldset disabled={busy}>
				<legend>{t.publicActions}</legend>
				<div className="choices">
					{(["like_comment", "public_reply"] as const).map((name) => (
						<label key={name}>
							<input
								type="checkbox"
								checked={toggles[name] ?? false}
								onChange={(e) => {
									setToggles({ ...toggles, [name]: e.target.checked });
									setNotice(undefined);
								}}
							/>
							{name === "like_comment" ? t.likeComment : t.publicReply}
							<Errors errors={errorsFor(errors, name)} t={t} />
						</label>
					))}
				</div>
				{toggles.public_reply && (
					<div className="field">
						<p className="hint">{t.variantsHint}</p>
						<Errors errors={errorsFor(errors, "public_reply_variants")} t={t} />
						{variants.map((variant, index) => (
							<div className="button-row reply-row" key={variantKeys[index]}>
								<div>
									<label className="stack">
										<span className="label">
											{t.variant} {index + 1}
										</span>
										<textarea
											rows={2}
											value={variant}
											aria-invalid={
												errorsFor(errors, "public_reply_variants", index)
													.length > 0
											}
											onChange={(e) =>
												change({
													public_reply_variants: variants.map((v, i) =>
														i === index ? e.target.value : v,
													),
												})
											}
										/>
									</label>
									<Errors
										errors={errorsFor(errors, "public_reply_variants", index)}
										t={t}
									/>
								</div>
								<button
									type="button"
									disabled={variants.length <= 1}
									aria-label={t.removeVariant}
									title={t.removeVariant}
									onClick={() => {
										setVariantKeys((keys) =>
											keys.filter((_, i) => i !== index),
										);
										change({
											public_reply_variants: variants.filter(
												(_, i) => i !== index,
											),
										});
									}}
								>
									<Trash2 size={17} />
								</button>
							</div>
						))}
						{variants.length < LIMITS.replyVariants && (
							<button
								type="button"
								className="add"
								onClick={() => {
									const key = nextKey.current++;
									setVariantKeys((keys) => [...keys, key]);
									change({ public_reply_variants: [...variants, ""] });
								}}
							>
								<Plus size={17} />
								{t.addVariant}
							</button>
						)}
					</div>
				)}
			</fieldset>

			<fieldset disabled={busy}>
				<legend>{t.welcome}</legend>
				<div className="choices">
					<label>
						<input
							type="checkbox"
							checked={toggles.welcome_message ?? false}
							onChange={(e) => {
								setToggles(
									setToggle(toggles, "welcome_message", e.target.checked),
								);
								setNotice(undefined);
							}}
						/>
						{t.welcomeToggle}
						<Errors errors={errorsFor(errors, "welcome_message")} t={t} />
					</label>
				</div>
				{toggles.welcome_message && (
					<>
						<div className="field">
							<label className="stack" htmlFor="welcome_text">
								{t.welcome}
							</label>
							<textarea
								id="welcome_text"
								rows={3}
								value={answers.welcome_text ?? ""}
								aria-invalid={errorsFor(errors, "welcome_text").length > 0}
								aria-describedby="welcome_text-count"
								onChange={(e) => change({ welcome_text: e.target.value })}
							/>
							<small id="welcome_text-count">
								{chars(answers.welcome_text ?? "")}/{LIMITS.buttonTextChars}
							</small>
							<Errors errors={errorsFor(errors, "welcome_text")} t={t} />
						</div>
						<div className="field">
							<label className="stack" htmlFor="welcome_button_title">
								{t.welcomeTitle}
							</label>
							<input
								id="welcome_button_title"
								value={answers.welcome_button_title ?? ""}
								aria-invalid={
									errorsFor(errors, "welcome_button_title").length > 0
								}
								aria-describedby="welcome_button_title-count"
								onChange={(e) =>
									change({ welcome_button_title: e.target.value })
								}
							/>
							<small id="welcome_button_title-count">
								{chars(answers.welcome_button_title ?? "")}/
								{LIMITS.buttonTitleChars}
							</small>
							<Errors
								errors={errorsFor(errors, "welcome_button_title")}
								t={t}
							/>
						</div>
					</>
				)}
			</fieldset>
			<fieldset disabled={busy}>
				<legend>{t.askToFollow}</legend>
				<div className="choices">
					<label>
						<input
							type="checkbox"
							checked={toggles.ask_to_follow ?? false}
							disabled={isLocked(toggles, "ask_to_follow")}
							aria-describedby="ask_to_follow-hint"
							onChange={(e) => {
								setToggles(
									setToggle(toggles, "ask_to_follow", e.target.checked),
								);
								setNotice(undefined);
							}}
						/>
						{t.askToFollowToggle}
					</label>
				</div>
				<p className="hint" id="ask_to_follow-hint">
					{isLocked(toggles, "ask_to_follow")
						? t.askToFollowLocked
						: t.askToFollowHint}
				</p>
				<Errors errors={errorsFor(errors, "ask_to_follow")} t={t} />
				{toggles.ask_to_follow && (
					<>
						<div className="field">
							<label className="stack" htmlFor="follow_text">
								{t.followText}
							</label>
							<textarea
								id="follow_text"
								rows={3}
								value={answers.follow_text ?? ""}
								aria-invalid={errorsFor(errors, "follow_text").length > 0}
								aria-describedby="follow_text-count"
								onChange={(e) => change({ follow_text: e.target.value })}
							/>
							<small id="follow_text-count">
								{chars(answers.follow_text ?? "")}/{LIMITS.buttonTextChars}
							</small>
							<Errors errors={errorsFor(errors, "follow_text")} t={t} />
						</div>
						<div className="field">
							<label className="stack" htmlFor="follow_button_title">
								{t.followTitle}
							</label>
							<input
								id="follow_button_title"
								value={answers.follow_button_title ?? ""}
								aria-invalid={
									errorsFor(errors, "follow_button_title").length > 0
								}
								aria-describedby="follow_button_title-count"
								onChange={(e) =>
									change({ follow_button_title: e.target.value })
								}
							/>
							<small id="follow_button_title-count">
								{chars(answers.follow_button_title ?? "")}/
								{LIMITS.buttonTitleChars}
							</small>
							<Errors errors={errorsFor(errors, "follow_button_title")} t={t} />
						</div>
					</>
				)}
			</fieldset>
			<fieldset disabled={busy}>
				<legend>{toggles.welcome_message ? t.sendAfterTap : t.sendLink}</legend>
				<p className="hint">{t.sendLinkHint}</p>
				<div className="field">
					<label className="stack" htmlFor="link_text">
						{t.linkText}
					</label>
					<textarea
						id="link_text"
						rows={4}
						aria-describedby="link_text-count"
						aria-invalid={errorsFor(errors, "link_text").length > 0}
						value={answers.link_text}
						onChange={(e) => change({ link_text: e.target.value })}
					/>
					<small
						id="link_text-count"
						className={text.used > text.limit ? "error" : undefined}
					>
						{text.used}/{text.limit}
					</small>
					<Errors errors={errorsFor(errors, "link_text")} t={t} />
				</div>
				<div className="field">
					<span>{t.buttons}</span>
					{answers.link_buttons.map((button, index) => (
						<div className="button-row" key={buttonKeys[index]}>
							<div>
								<label className="stack">
									<span className="label">{t.buttonTitle}</span>
									<input
										aria-invalid={
											errorsFor(errors, "link_buttons", index, "title").length >
											0
										}
										value={button.title}
										onChange={(e) =>
											setButton(index, { title: e.target.value })
										}
									/>
								</label>
								<Errors
									errors={errorsFor(errors, "link_buttons", index, "title")}
									t={t}
								/>
							</div>
							<div>
								<label className="stack">
									<span className="label">{t.buttonUrl}</span>
									<input
										type="url"
										inputMode="url"
										aria-invalid={
											errorsFor(errors, "link_buttons", index, "url").length > 0
										}
										value={button.url}
										placeholder="https://example.com"
										onChange={(e) => setButton(index, { url: e.target.value })}
									/>
								</label>
								<Errors
									errors={errorsFor(errors, "link_buttons", index, "url")}
									t={t}
								/>
							</div>
							<button
								type="button"
								aria-label={t.removeButton}
								title={t.removeButton}
								disabled={answers.link_buttons.length <= 1}
								onClick={() => {
									setButtonKeys((keys) => keys.filter((_, i) => i !== index));
									change({
										link_buttons: answers.link_buttons.filter(
											(_, i) => i !== index,
										),
									});
								}}
							>
								<Trash2 size={17} />
							</button>
						</div>
					))}
					{answers.link_buttons.length < LIMITS.buttons && (
						<button
							type="button"
							className="add"
							onClick={() => {
								setButtonKeys((keys) => [...keys, nextKey.current++]);
								change({
									link_buttons: [
										...answers.link_buttons,
										{ title: "", url: "" },
									],
								});
							}}
						>
							<Link2 size={17} />
							{t.addButton}
						</button>
					)}
					<Errors errors={errorsFor(errors, "link_buttons")} t={t} />
				</div>
			</fieldset>

			<div className="actions">
				{notice && <p role="status">{notice}</p>}
				<button type="submit" disabled={busy}>
					{t.save}
				</button>
				{automation.status === "inactive" ? (
					// Publishing never reactivates: reactivate first.
					<small>{t.inactiveHint}</small>
				) : (
					<button
						className="primary"
						type="button"
						disabled={busy}
						onClick={() => submit(true)}
					>
						<Zap size={18} />
						{automation.status === "draft" ? t.activate : t.publish}
					</button>
				)}
			</div>

			<section className="lifecycle" aria-label={t.manage}>
				{automation.status === "active" && (
					<button
						type="button"
						disabled={busy}
						onClick={() => lifecycle("deactivate")}
					>
						<Pause size={17} />
						{t.deactivate}
					</button>
				)}
				{automation.status === "inactive" && (
					<button
						type="button"
						disabled={busy}
						onClick={() => lifecycle("reactivate")}
					>
						<Play size={17} />
						{t.reactivate}
					</button>
				)}
				{confirming ? (
					<div className="confirm">
						<p>{t.deleteConfirm}</p>
						<div>
							<button
								type="button"
								className="danger"
								disabled={busy}
								onClick={() => lifecycle("delete")}
							>
								<Trash2 size={17} />
								{t.deleteForever}
							</button>
							<button
								type="button"
								disabled={busy}
								onClick={() => setConfirming(false)}
							>
								{t.cancel}
							</button>
						</div>
					</div>
				) : (
					<button
						type="button"
						className="delete"
						disabled={busy}
						onClick={() => setConfirming(true)}
					>
						<Trash2 size={17} />
						{t.delete}
					</button>
				)}
			</section>
		</form>
	);
}
