import { useRef, useState } from "react";
import { X } from "lucide-react";
import { parseKeywords } from "./quickAutomation";

/**
 * Keywords as chips. A comma, Enter or leaving the field closes the one being
 * typed; it already counts before that, so saving never drops it.
 */
export function KeywordsInput({
	id,
	value,
	onChange,
	placeholder,
	removeLabel,
	invalid,
	invalidItems,
	describedBy,
}: {
	id: string;
	value: string[];
	onChange: (keywords: string[]) => void;
	placeholder: string;
	removeLabel: string;
	invalid: boolean;
	invalidItems: number[];
	describedBy: string;
}) {
	const [closed, setClosed] = useState(value);
	const [typing, setTyping] = useState("");
	const input = useRef<HTMLInputElement>(null);
	function update(keywords: string[], text: string) {
		const unique = [...new Set(keywords)];
		setClosed(unique);
		setTyping(text);
		onChange([...new Set([...unique, ...parseKeywords(text)])]);
	}
	const close = () => {
		if (typing) update([...closed, ...parseKeywords(typing)], "");
	};
	return (
		// biome-ignore lint/a11y/noStaticElementInteractions lint/a11y/useKeyWithClickEvents: extends the click area of the input inside
		<div
			className="input chips"
			data-invalid={invalid || undefined}
			onClick={(event) => {
				if (event.target === event.currentTarget) input.current?.focus();
			}}
		>
			{closed.map((keyword, index) => (
				<span
					className="keyword"
					data-invalid={invalidItems.includes(index) || undefined}
					key={keyword}
				>
					{keyword}
					<button
						aria-label={removeLabel.replace("{keyword}", () => keyword)}
						onClick={() => {
							update(
								closed.filter((k) => k !== keyword),
								typing,
							);
							input.current?.focus();
						}}
						type="button"
					>
						<X aria-hidden="true" />
					</button>
				</span>
			))}
			<input
				aria-describedby={describedBy}
				aria-invalid={invalid}
				autoCapitalize="none"
				autoComplete="off"
				enterKeyHint="done"
				id={id}
				onBlur={close}
				onChange={(event) => {
					const parts = event.target.value.split(",");
					const rest = parts.pop() ?? "";
					update(
						[...closed, ...parseKeywords(parts.join(","))],
						parts.length ? rest.trimStart() : rest,
					);
				}}
				onKeyDown={(event) => {
					if (event.nativeEvent.isComposing) return;
					if (event.key === "Enter") {
						event.preventDefault();
						close();
					} else if (event.key === "Backspace" && !typing && closed.length)
						update(closed.slice(0, -1), "");
				}}
				placeholder={closed.length ? "" : placeholder}
				ref={input}
				value={typing}
			/>
		</div>
	);
}
