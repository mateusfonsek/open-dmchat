/**
 * DMChat's mark: a letter D that is a speech bubble, with a face. The eyes are
 * holes, so it works in one colour on any background. `public/favicon.svg`
 * draws the same path; the app icons are a 3D render of it.
 */
export function Logo() {
	return (
		<svg aria-hidden="true" className="logo" viewBox="6 5 50 57">
			<path
				d="M8 13a7 7 0 0 1 7-7h17a22.5 22.5 0 0 1 0 45h-3.5l-9.7 8.9a2.2 2.2 0 0 1-3.7-1.6V51H15a7 7 0 0 1-7-7zM24.25 27.5a3.75 6.5 0 0 1 7.5 0a3.75 6.5 0 0 1-7.5 0zM38.25 27.5a3.75 6.5 0 0 1 7.5 0a3.75 6.5 0 0 1-7.5 0z"
				fill="currentColor"
				fillRule="evenodd"
			/>
		</svg>
	);
}
