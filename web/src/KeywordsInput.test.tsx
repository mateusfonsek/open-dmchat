import { useState } from "react";
import { afterEach, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { KeywordsInput } from "./KeywordsInput";

afterEach(cleanup);

let value: string[];
function Field({ initial = [] }: { initial?: string[] }) {
	const [keywords, setKeywords] = useState(initial);
	value = keywords;
	return (
		<KeywordsInput
			describedBy=""
			id="k"
			invalid={false}
			invalidItems={[]}
			onChange={setKeywords}
			placeholder="type here"
			removeLabel="Remove {keyword}"
			value={keywords}
		/>
	);
}
const input = () => screen.getByRole("textbox") as HTMLInputElement;
const type = (text: string) =>
	fireEvent.change(input(), { target: { value: text } });

it("counts a keyword while it is typed and closes it on comma, Enter and blur", () => {
	render(<Field />);
	type("link");
	expect(value).toEqual(["link"]);
	type("link,");
	expect(input().value).toBe("");
	screen.getByLabelText("Remove link");
	type("free guide");
	fireEvent.keyDown(input(), { key: "Enter" });
	type("ebook");
	fireEvent.blur(input());
	expect(value).toEqual(["link", "free guide", "ebook"]);
	expect(input().value).toBe("");
});

it("splits pasted lists and drops repeats", () => {
	render(<Field initial={["link"]} />);
	type("guide, link, , ebook");
	expect(value).toEqual(["link", "guide", "ebook"]);
});

it("removes by its button and with Backspace on an empty field", () => {
	render(<Field initial={["a", "b", "c"]} />);
	fireEvent.click(screen.getByLabelText("Remove a"));
	expect(value).toEqual(["b", "c"]);
	fireEvent.keyDown(input(), { key: "Backspace" });
	expect(value).toEqual(["b"]);
});
