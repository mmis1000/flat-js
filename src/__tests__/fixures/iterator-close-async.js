const out = globalThis.report;
const log = [];
const ait = (name, ret) => ({ [Symbol.asyncIterator]() { let i = 0; return { next: async () => ({ value: i, done: i++ > 2 }), return() { log.push("close " + name); return ret ? ret() : Promise.resolve().then(() => { log.push("closed " + name); return {} }) } } } });
const boom = () => { throw Error("boom") };
(async () => {
    const run = async (n, f) => { log.push(n); try { log.push("= " + await f()) } catch (e) { log.push("! " + (e instanceof TypeError ? "TypeError" : e.message)) } };
    await run("throw", async () => { for await (const x of ait("a")) boom() });
    await run("break", async () => { for await (const x of ait("a")) break; return "after" });
    await run("return", async () => { for await (const x of ait("a")) return 3 });
    await run("nested", async () => { for await (const x of ait("a")) for (const y of [1, 2]) for await (const z of ait("b")) return 3 });
    await run("await rejects", async () => { for await (const x of ait("a")) await Promise.reject(Error("rej")) });
    await run("continue outer", async () => { let n = 0; o: for await (const x of ait("a")) for await (const z of ait("b")) { n++; continue o } return n });
    await run("close rejects", async () => { for await (const x of ait("a", () => Promise.reject(Error("cr")))) break });
    await run("close rejects on throw", async () => { for await (const x of ait("a", () => Promise.reject(Error("cr")))) boom() });
    await run("close not object", async () => { for await (const x of ait("a", () => 1)) break });
    await run("sync source", async () => { for await (const x of [Promise.resolve(1), 2]) boom() });
    async function* ag() { for await (const x of ait("a")) yield x }
    await run("asyncgen return", async () => { const g = ag(); await g.next(); return JSON.stringify(await g.return(9)) });
    await run("asyncgen loop", async () => { for await (const x of ag()) if (x) break; return 1 });
})().then(() => out(log));
