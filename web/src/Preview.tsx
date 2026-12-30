import { type ReactNode, useEffect, useId, useRef } from "react";
import { ChevronLeft, Heart, Image, UserRound } from "lucide-react";
import { pictureOf } from "./automation";
import type { Account } from "./generated/Account";
import type { MediaItem } from "./generated/MediaItem";
import type { Texts } from "./i18n";
import type { LinkAnswers } from "./quickAutomation";
import { STEPS, type Step } from "./steps";
import { Avatar } from "./ui";

export type PreviewTab = "post" | "comments" | "dm";
const TABS: PreviewTab[] = ["post", "comments", "dm"];

function Person() {
	return (
		<span className="avatar person">
			<UserRound aria-hidden="true" />
		</span>
	);
}

function Bubble({
	text,
	buttons,
	missing,
}: {
	text: string;
	buttons: string[];
	missing: string;
}) {
	return (
		<span className="bubble">
			{text.trim() ? text : <span className="missing">{missing}</span>}
			{buttons.map((title, index) => (
				<span className="bubble-button" key={index}>
					{title.trim() || "…"}
				</span>
			))}
		</span>
	);
}

function Comment({
	person,
	name,
	children,
	liked,
	reply,
}: {
	person: ReactNode;
	name: string;
	children: ReactNode;
	liked?: boolean;
	reply?: boolean;
}) {
	return (
		<span className={`comment${reply ? " reply" : ""}`}>
			{person}
			<span>
				<strong>{name}</strong> {children}
			</span>
			{liked && <Heart aria-hidden="true" className="liked" />}
		</span>
	);
}

/** What the contact will see, following the form as it is typed. */
export function Preview({
	account,
	answers,
	toggles,
	post,
	step,
	tab,
	onStep,
	onTab,
	t,
}: {
	account: Account;
	answers: LinkAnswers;
	toggles: Record<string, boolean>;
	post?: MediaItem;
	step: Step | undefined;
	tab: PreviewTab;
	onStep: (step: Step) => void;
	onTab: (tab: PreviewTab) => void;
	t: Texts;
}) {
	const p = t.preview;
	const screen = useRef<HTMLDivElement>(null);
	const id = useId();
	const tabs = useRef<(HTMLButtonElement | null)[]>([]);
	// Keeps the block being edited in sight, without moving the page.
	useEffect(() => {
		const view = screen.current;
		const block = view?.querySelector<HTMLElement>(".block.current");
		if (view && block)
			view.scrollTop =
				block.offsetTop - (view.clientHeight - block.offsetHeight) / 2;
	}, [step, tab, toggles, answers]);

	const block = (at: Step, children: ReactNode) => (
		<button
			aria-label={p.edit
				.replace("{number}", String(STEPS.indexOf(at) + 1))
				.replace("{step}", t.steps[at])}
			className={`block${step === at ? " current" : ""}`}
			onClick={() => onStep(at)}
			type="button"
		>
			{step === at && (
				<span aria-hidden="true" className="block-step">
					{p.step.replace("{number}", String(STEPS.indexOf(at) + 1))}
				</span>
			)}
			{children}
		</button>
	);
	const own = <Avatar picture={account.picture} username={account.username} />;
	const reply = toggles.public_reply
		? answers.public_reply_variants?.[0]
		: undefined;
	const comments = (
		<>
			{block(
				"trigger",
				<Comment
					liked={toggles.like_comment}
					name={p.person}
					person={<Person />}
				>
					{answers.keywords[0] ?? (
						<span className="missing">{p.noKeyword}</span>
					)}
				</Comment>,
			)}
			{toggles.public_reply
				? block(
						"public",
						<Comment name={account.username} person={own} reply>
							{reply?.trim() || <span className="missing">{p.noText}</span>}
						</Comment>,
					)
				: toggles.like_comment &&
					block("public", <span className="aside">{p.liked}</span>)}
		</>
	);
	const picture = pictureOf(post);
	const any = answers.post_scope === "any";
	return (
		<section aria-label={p.title} className="stage">
			<div className="phone">
				<div className="phone-head">
					{tab === "dm" ? (
						<>
							<ChevronLeft aria-hidden="true" />
							{own}
							{account.username}
						</>
					) : (
						p.tabs[tab]
					)}
				</div>
				<div
					aria-labelledby={`${id}-${tab}`}
					className={`phone-screen ${tab}`}
					id={id}
					ref={screen}
					role="tabpanel"
				>
					{tab === "post" ? (
						block(
							"trigger",
							<>
								<span className="post-picture">
									{picture && !any ? (
										<img alt="" referrerPolicy="no-referrer" src={picture} />
									) : (
										<>
											<Image aria-hidden="true" />
											{any ? p.anyPost : post ? "" : p.noPost}
										</>
									)}
								</span>
								{post && !any && (
									<span className="post-caption">
										<strong>{account.username}</strong>{" "}
										{post.caption || t.noCaption}
									</span>
								)}
							</>,
						)
					) : tab === "comments" ? (
						comments
					) : (
						<>
							{comments}
							<p className="aside">{p.direct}</p>
							{toggles.welcome_message && (
								<>
									{block(
										"welcome",
										<Bubble
											buttons={[answers.welcome_button_title ?? ""]}
											missing={p.noText}
											text={answers.welcome_text ?? ""}
										/>,
									)}
									<p className="tap">{answers.welcome_button_title || "…"}</p>
								</>
							)}
							{toggles.welcome_message && toggles.ask_to_follow && (
								<>
									{block(
										"follow",
										<Bubble
											buttons={[answers.follow_button_title ?? ""]}
											missing={p.noText}
											text={answers.follow_text ?? ""}
										/>,
									)}
									<p className="aside">{p.onlyNew}</p>
								</>
							)}
							{block(
								"link",
								<Bubble
									buttons={answers.link_buttons.map((b) => b.title)}
									missing={p.noText}
									text={answers.link_text}
								/>,
							)}
						</>
					)}
				</div>
			</div>
			<div aria-label={p.title} className="segmented" role="tablist">
				{TABS.map((name, index) => (
					<button
						aria-controls={id}
						aria-selected={tab === name}
						id={`${id}-${name}`}
						key={name}
						onClick={() => onTab(name)}
						onKeyDown={(event) => {
							const move =
								event.key === "ArrowRight"
									? 1
									: event.key === "ArrowLeft"
										? -1
										: 0;
							if (!move) return;
							const to = (index + move + TABS.length) % TABS.length;
							onTab(TABS[to]);
							tabs.current[to]?.focus();
						}}
						ref={(element) => {
							tabs.current[index] = element;
						}}
						role="tab"
						tabIndex={tab === name ? 0 : -1}
						type="button"
					>
						{p.tabs[name]}
					</button>
				))}
			</div>
		</section>
	);
}

/** What DMChat does, shown on the sign-in screen. */
export function SampleConversation({ t }: { t: Texts }) {
	const s = t.sample;
	return (
		<div aria-hidden="true" className="sample">
			<Comment liked name={t.preview.person} person={<Person />}>
				{s.comment}
			</Comment>
			<Comment name={s.account} person={<Avatar username={s.account} />} reply>
				{s.reply}
			</Comment>
			<p className="aside">{t.preview.direct}</p>
			<Bubble buttons={[s.button]} missing="" text={s.message} />
		</div>
	);
}
