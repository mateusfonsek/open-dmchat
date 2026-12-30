// jsdom implements neither modal dialogs nor scrolling. Some tests run in Node.
if (typeof window !== "undefined") {
	HTMLDialogElement.prototype.showModal ??= function () {
		this.open = true;
	};
	HTMLDialogElement.prototype.close ??= function () {
		this.open = false;
	};
	window.scrollTo = () => {};
}
