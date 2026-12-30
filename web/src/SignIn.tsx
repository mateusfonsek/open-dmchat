import { type ReactNode, useEffect, useState } from "react";
import { CircleAlert, Heart, LogIn, Pointer, Send } from "lucide-react";
import type { Texts } from "./i18n";
import { Logo } from "./Logo";

/** Flat drawings standing in for the owner's posts. */
const ART: ReactNode[] = [
	<>
		<path d="M0 0h320v240H0z" fill="#ffd9a8" />
		<circle cx="232" cy="72" fill="#ff8a5c" r="34" />
		<path d="M0 176 74 74l46 62 44-70 92 118v56H0z" fill="#3f6b7d" />
		<path
			d="m74 74 24 33-15 9-11-8-16 13-8-11zM164 66l26 33-14 11-13-10-16 8-5-7z"
			fill="#fff6e9"
		/>
		<path d="M0 190q62-34 132-10t188-12v72H0z" fill="#24505c" />
		<path d="M0 214q90-24 172-4t148-6v36H0z" fill="#17383f" />
		<path
			d="M150 240q-8-22 22-28t18-20"
			fill="none"
			stroke="#ffd9a8"
			strokeDasharray="7 7"
			strokeWidth="4"
		/>
	</>,
	<>
		<path d="M0 0h320v240H0z" fill="#cfe3c8" />
		<path d="M0 168h320v72H0z" fill="#f6ead6" />
		<ellipse cx="160" cy="188" fill="#d9c4a0" rx="124" ry="18" />
		<path
			d="M54 160q0-78 106-78t106 78q0 26-24 26H78q-24 0-24-26z"
			fill="#b9682f"
		/>
		<path d="M66 148q10-54 94-54t94 54q-40-26-94-26t-94 26z" fill="#d98a45" />
		<path
			d="m106 106 18 30M146 98l14 34M188 100l8 32"
			stroke="#f9e2b8"
			strokeLinecap="round"
			strokeWidth="8"
		/>
		<path
			d="M118 66q-10-12 0-24t0-24M160 60q-10-12 0-24t0-24M202 66q-10-12 0-24t0-24"
			fill="none"
			stroke="#fff"
			strokeLinecap="round"
			strokeWidth="5"
		/>
	</>,
	<>
		<path d="M0 0h320v240H0z" fill="#f7c9cf" />
		<path d="M0 186h320v54H0z" fill="#8c2f45" />
		<rect fill="#fff" height="150" rx="12" width="184" x="68" y="50" />
		<path d="M80 50h160q12 0 12 12v28H68V62q0-12 12-12z" fill="#d8425a" />
		<path
			d="M112 38v26M208 38v26"
			stroke="#5e1c2d"
			strokeLinecap="round"
			strokeWidth="9"
		/>
		<path
			d="M92 112h24v18H92zM128 112h24v18h-24zM164 112h24v18h-24zM200 112h24v18h-24zM92 140h24v18H92zM128 140h24v18h-24zM200 140h24v18h-24zM92 168h24v18H92zM128 168h24v18h-24z"
			fill="#f3dfe2"
		/>
		<circle cx="176" cy="149" fill="#ffc94d" r="17" />
		<path
			d="m168 149 6 6 11-12"
			fill="none"
			stroke="#5e1c2d"
			strokeLinecap="round"
			strokeLinejoin="round"
			strokeWidth="4"
		/>
	</>,
];

/** When each moment of the conversation appears, in milliseconds. */
const MOMENTS = [350, 850, 1250, 1750, 2650];
const [COMMENTED, LIKED, REPLIED, TYPING, DELIVERED] = [1, 2, 3, 4, 5];

/**
 * The product at work: choosing a keyword plays what a contact lives, from
 * the comment to the link. All of it is always in the document, so nothing
 * moves around and nothing depends on the animation.
 */
function Demo({ t }: { t: Texts }) {
	const d = t.demo;
	const [scene, setScene] = useState(0);
	const [play, setPlay] = useState(0);
	const [moment, setMoment] = useState(0);
	const [tried, setTried] = useState(false);
	useEffect(() => {
		if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
			setMoment(DELIVERED);
			return;
		}
		setMoment(0);
		const timers = MOMENTS.map((delay, index) =>
			setTimeout(() => setMoment(index + 1), delay),
		);
		return () => timers.forEach(clearTimeout);
	}, [play]);
	const at = (from: number) => (moment >= from ? "shown" : "");
	const { keyword, caption, message, button } = d.scenes[scene];
	return (
		<section
			aria-label={d.title}
			className={`demo scene-${scene}${!tried && moment === DELIVERED ? " inviting" : ""}`}
		>
			<div className="demo-scene">
				<fieldset className="demo-keywords">
					<legend>
						<Pointer aria-hidden="true" />
						{d.invite}
					</legend>
					{d.scenes.map((s, index) => (
						<button
							aria-pressed={scene === index}
							key={s.keyword}
							onClick={() => {
								setScene(index);
								setPlay(play + 1);
								setTried(true);
							}}
							type="button"
						>
							<svg
								aria-hidden="true"
								preserveAspectRatio="xMidYMid slice"
								viewBox="0 0 320 240"
							>
								{ART[index]}
							</svg>
							{s.keyword}
						</button>
					))}
				</fieldset>
				<div className="demo-post">
					<p className="demo-author">
						<span aria-hidden="true">{d.account[0].toUpperCase()}</span>
						{d.account}
					</p>
					<svg
						aria-hidden="true"
						key={scene}
						preserveAspectRatio="xMidYMid slice"
						viewBox="0 0 320 240"
					>
						{ART[scene]}
					</svg>
					<p className="demo-caption">{caption}</p>
				</div>
				<div className="demo-thread">
					<p className={`demo-comment ${at(COMMENTED)}`}>
						<strong>{d.person}</strong> {keyword}
						<Heart aria-hidden="true" className={at(LIKED)} />
					</p>
					<p className={`demo-comment own ${at(REPLIED)}`}>
						<strong>{d.account}</strong> {d.reply}
					</p>
					<div className={`demo-dm ${at(TYPING)}`}>
						<p className="demo-dm-head">
							<Send aria-hidden="true" />
							{d.direct}
						</p>
						<div className={`demo-dm-body ${at(DELIVERED)}`}>
							<p>{message}</p>
							<span>{button}</span>
						</div>
						{moment === TYPING && (
							<div aria-hidden="true" className="demo-typing">
								<i />
								<i />
								<i />
							</div>
						)}
					</div>
				</div>
			</div>
		</section>
	);
}

export function SignIn({
	t,
	failed,
	language,
}: {
	t: Texts;
	failed: boolean;
	/** The language control. */
	language: ReactNode;
}) {
	return (
		<div className="sign-in">
			<header>
				<span className="brand">
					<Logo />
					DMChat
				</span>
				{language}
			</header>
			<main>
				<h1>{t.headline}</h1>
				<p className="sign-in-intro">{t.intro}</p>
				{failed && (
					<div className="callout bad" role="alert">
						<CircleAlert aria-hidden="true" />
						<p>{t.authError}</p>
					</div>
				)}
				<a className="btn primary" href="/api/auth/start">
					<LogIn aria-hidden="true" />
					{t.enter}
				</a>
				<p className="sign-in-note">{t.requirement}</p>
				<Demo t={t} />
			</main>
		</div>
	);
}
