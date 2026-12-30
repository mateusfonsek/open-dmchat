import { expect, it } from "vitest";
import { parseRoute, paths } from "./router";

it("reads every path it writes, and nothing else", () => {
	for (const name of [
		"login",
		"accounts",
		"automations",
		"held",
		"settings",
	] as const)
		expect(parseRoute(paths[name])).toEqual({ name });
	expect(parseRoute(paths.automation("a"))).toEqual({
		name: "automation",
		id: "a",
	});
	expect(parseRoute(paths.activity("a"))).toEqual({
		name: "activity",
		id: "a",
	});
	expect(parseRoute(paths.activity("a", "r"))).toEqual({
		name: "activity",
		id: "a",
		run: "r",
	});
	for (const path of [
		"/",
		"/x",
		"/held/1",
		"/automations/a/x",
		"/automations/a/activity/r/x",
	])
		expect(parseRoute(path)).toEqual({ name: "unknown" });
});
