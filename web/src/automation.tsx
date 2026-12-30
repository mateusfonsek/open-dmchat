import { Fragment, type ReactNode } from "react";
import type { Automation } from "./generated/Automation";
import type { MediaItem } from "./generated/MediaItem";
import type { Texts } from "./i18n";
import type { LinkAnswers } from "./quickAutomation";
import { Badge } from "./ui";

export const answersOf = (automation: Automation) =>
	automation.answers as LinkAnswers;

/** The owner's name for it or, without one, its keywords. */
export function titleOf(automation: Automation, t: Texts): string {
	return (
		automation.name || answersOf(automation).keywords.join(", ") || t.untitled
	);
}

/**
 * The post scope that matters for the list: what is published for live
 * automations (the draft may differ), the saved form for drafts.
 */
export function scopeOf(automation: Automation): {
	scope: "specific" | "any";
	mediaId: string | null;
} {
	if (automation.status !== "draft" && automation.live_post_scope)
		return {
			scope: automation.live_post_scope,
			mediaId: automation.live_media_id,
		};
	const answers = answersOf(automation);
	return { scope: answers.post_scope, mediaId: answers.media_id };
}

export function pictureOf(post?: MediaItem): string | null {
	if (!post) return null;
	return (
		post.thumbnail_url ?? (post.media_type === "VIDEO" ? null : post.media_url)
	);
}

const CAPTION_CHARS = 60;

/** The first line of a caption, short enough to sit inside a sentence. */
export function shortCaption(caption: string): string {
	const line = caption.trim().split("\n")[0].trim();
	const chars = [...line];
	return chars.length > CAPTION_CHARS
		? `${chars.slice(0, CAPTION_CHARS).join("").trimEnd()}…`
		: line;
}

/** Fills a text's {placeholders} with elements. */
function fillNodes(text: string, values: Record<string, ReactNode>) {
	return text
		.split(/(\{\w+\})/)
		.map((part, index) => (
			<Fragment key={index}>
				{part.startsWith("{") ? values[part.slice(1, -1)] : part}
			</Fragment>
		));
}

/**
 * What starts the automation, as a sentence. The API does not expose the
 * published keywords, so with unpublished changes the saved ones may be newer
 * than what matches.
 */
export function Trigger({
	automation,
	posts,
	t,
}: {
	automation: Automation;
	posts?: MediaItem[] | null;
	t: Texts;
}) {
	const { keywords } = answersOf(automation);
	const { scope, mediaId } = scopeOf(automation);
	if (!keywords.length) return <>{t.trigger.noKeyword}</>;
	const caption = posts?.find((p) => p.id === mediaId)?.caption;
	const sentence =
		scope === "any"
			? t.trigger.any
			: !mediaId
				? t.trigger.missing
				: caption
					? t.trigger.post
					: t.trigger.one;
	return (
		<>
			{fillNodes(sentence, {
				keywords: keywords.map((keyword, index) => (
					<Fragment key={index}>
						{index > 0 && ` ${t.trigger.or} `}
						<span className="keyword">{keyword}</span>
					</Fragment>
				)),
				post: caption ? shortCaption(caption) : "",
			})}
		</>
	);
}

/** The status badge, plus "unpublished changes" once something is live. */
export function Status({
	automation,
	t,
}: {
	automation: Automation;
	t: Texts;
}) {
	return (
		<span className="badges">
			<Badge state={automation.status}>{t.status[automation.status]}</Badge>
			{automation.status !== "draft" && automation.has_unpublished_changes && (
				<Badge state="changes">{t.unpublished}</Badge>
			)}
		</span>
	);
}
