#!/usr/bin/env -S deno run --allow-run=docker --allow-read --allow-write
/**
 * mdds 예제 reliable 을 mdds 컨테이너 둘에서 실행하고 캡처와 로그를 captures/mdds-mdds/ 에 남긴다
 * (chapter10). 두 참가자는 SPDP 로 서로를 찾고, 예제의 임시 규칙으로 reliable writer 와 reader 를
 * 매칭한다 (SEDP 는 chapter11).
 *
 *   ./capture-reliable-scenario.ts <이름>           예: ./capture-reliable-scenario.ts reliable
 *   ./capture-reliable-scenario.ts --list          시나리오 이름 목록
 *   ./capture-reliable-scenario.ts --force <이름>  기존 결과를 덮어쓴다
 *
 * 시나리오:
 *   reliable       mdds1 에 구독자, mdds2 에 발행자. 번호 1-100 을 20ms 간격으로 쓴다.
 *   reliable-loss  같은 것을 mdds2 의 eth0 에서 나가는 패킷의 20% 를 버리고 (tc netem) 한다.
 *
 * 결과 (호스트 경로. 컨테이너 안에서는 /captures/mdds-mdds/):
 *   <이름>.pcap      mdds1 eth0 의 udp, igmp (구독자 쪽. 손실은 그 앞에서 일어난다)
 *   <이름>.pub.log   발행자 출력
 *   <이름>.sub.log   구독자 출력
 *
 * 전제: docker/ 에서 docker compose build tools 와 docker compose up -d mdds1 mdds2 를 마쳤다.
 * 런타임: Deno 2 (외부 모듈 없음). 권한은 docker 실행과 파일 읽기/쓰기뿐이다.
 */

// ---------------------------------------------------------------------------
// 시나리오 표
// ---------------------------------------------------------------------------

type Container = "mdds1" | "mdds2";

interface Scenario {
  /** 발행자 컨테이너의 eth0 에서 나가는 패킷을 버리는 비율 (%). 0 이면 netem 을 걸지 않는다. */
  loss: number;
}

const SCENARIOS: Record<string, Scenario> = {
  "reliable": { loss: 0 },
  "reliable-loss": { loss: 20 },
};

const SUB: Container = "mdds1";
const PUB: Container = "mdds2";
const ADDRESS: Record<Container, string> = { mdds1: "172.28.0.20", mdds2: "172.28.0.21" };
/** 구독자가 스스로 끝나기까지의 초. 발행 (100번, 20ms 간격) 과 확인이 끝날 만큼 둔다. */
const SUB_SECONDS = 15;

// ---------------------------------------------------------------------------
// docker 호출
// ---------------------------------------------------------------------------

const DIR = "mdds-mdds";
const DOCKER_DIR = import.meta.dirname!; // compose.yaml 이 있는 곳
const HOST_OUT = `${DOCKER_DIR}/../captures/${DIR}`;
const OUT = `/captures/${DIR}`; // 컨테이너 안 경로 (바인드 마운트)

/** docker 명령 결과. ok 는 종료 코드 0 여부, stdout 은 앞뒤 공백을 지운 표준 출력이다. */
interface CommandResult {
  ok: boolean;
  stdout: string;
}

/** `docker compose <args>` 를 실행하고 결과를 돌려준다. stderr 는 그대로 터미널로 보낸다. */
async function compose(...args: string[]): Promise<CommandResult> {
  const { code, stdout } = await new Deno.Command("docker", {
    args: ["compose", ...args],
    cwd: DOCKER_DIR,
    stdout: "piped",
    stderr: "inherit",
  }).output();
  return { ok: code === 0, stdout: new TextDecoder().decode(stdout).trim() };
}

/** 컨테이너 안에서 명령을 실행하고 끝날 때까지 기다린다. -T: 스크립트라 TTY 가 없다. */
function exec(container: Container, ...cmd: string[]): Promise<CommandResult> {
  return compose("exec", "-T", container, ...cmd);
}

/** 컨테이너 안에서 명령을 띄워 두고 바로 돌아온다 (docker compose exec -d). */
async function spawn(container: Container, ...cmd: string[]): Promise<void> {
  const { ok } = await compose("exec", "-T", "-d", container, ...cmd);
  if (!ok) throw new Error(`failed to start in ${container}: ${cmd.join(" ")}`);
}

/** 명령의 stdout/stderr 를 컨테이너 안 로그 파일로 보낸다. 리다이렉트는 sh -c 안에서 한다. */
function logged(cmd: string[], log: string): string[] {
  return ["sh", "-c", `exec ${cmd.map(shQuote).join(" ")} > ${shQuote(log)} 2>&1`];
}

/** sh -c 문자열 안에 넣을 수 있게 작은따옴표로 감싼다. */
function shQuote(s: string): string {
  return /^[\w./=:-]+$/.test(s) ? s : `'${s.replaceAll("'", `'\\''`)}'`;
}

async function isRunning(container: Container, process: string): Promise<boolean> {
  return (await exec(container, "pgrep", "-x", process)).ok;
}

const sleep = (sec: number): Promise<void> => new Promise<void>((r) => setTimeout(r, sec * 1000));

function log(msg: string): void {
  const t = new Date().toTimeString().slice(0, 8);
  console.log(`[${t}] ${msg}`);
}

function fail(msg: string): never {
  console.error(`error: ${msg}`);
  Deno.exit(1);
}

async function exists(path: string): Promise<boolean> {
  try {
    await Deno.stat(path);
    return true;
  } catch (e) {
    if (e instanceof Deno.errors.NotFound) return false;
    throw e;
  }
}

/** 남아 있는 reliable, tcpdump 와 걸어 둔 netem 을 찾는다. */
async function leftovers(): Promise<string[]> {
  const found: string[] = [];
  for (const c of [SUB, PUB]) {
    for (const p of ["reliable", "tcpdump"]) {
      if (await isRunning(c, p)) found.push(`${c}:${p}`);
    }
    const { stdout } = await exec(c, "tc", "qdisc", "show", "dev", "eth0");
    if (stdout.includes("netem")) found.push(`${c}:netem`);
  }
  return found;
}

// ---------------------------------------------------------------------------
// 실행
// ---------------------------------------------------------------------------

async function main(args: string[]): Promise<void> {
  const names = Object.keys(SCENARIOS);
  const force = args.includes("--force");
  const argv = args.filter((a) => a !== "--force");
  if (argv[0] === "--list") {
    console.log(names.join("\n"));
    return;
  }
  if (argv.length !== 1 || !(argv[0] in SCENARIOS)) {
    console.error(`usage: capture-reliable-scenario.ts [--force] <scenario> | --list`);
    console.error(`scenarios: ${names.join(" ")}`);
    Deno.exit(2);
  }
  const name = argv[0];
  const s = SCENARIOS[name];
  const exts = ["pcap", "pub.log", "sub.log"];

  // --- 사전 검사 ---
  for (const c of [SUB, PUB]) {
    const { stdout } = await compose("ps", "-q", "--status", "running", c);
    if (!stdout) fail(`container '${c}' is not running. Run: docker compose up -d mdds1 mdds2`);
  }
  const left = await leftovers();
  if (left.length) {
    fail(
      `left from a previous run: ${left.join(" ")}\n` +
        `  e.g.: docker compose exec mdds2 tc qdisc del dev eth0 root`,
    );
  }
  // 캡처는 커밋되는 참고 자료라 실수로 덮어쓰지 않는다.
  if (!force) {
    for (const ext of exts) {
      if (await exists(`${HOST_OUT}/${name}.${ext}`)) {
        fail(`captures/${DIR}/${name}.${ext} exists. Use --force to overwrite.`);
      }
    }
  }
  // 호스트에서 만든다 (컨테이너가 만들면 Linux 호스트에서는 root 소유가 된다)
  await Deno.mkdir(HOST_OUT, { recursive: true });
  log(`${name}: loss ${s.loss}% on ${PUB} eth0`);

  // 1. 손실을 건다. 발행자 컨테이너에서 나가는 패킷 (DATA, HEARTBEAT, SPDP) 의 일부를 버린다.
  if (s.loss > 0) {
    const { ok } = await exec(
      PUB,
      "tc",
      "qdisc",
      "add",
      "dev",
      "eth0",
      "root",
      "netem",
      "loss",
      `${s.loss}%`,
    );
    if (!ok) fail(`tc netem failed in ${PUB} (needs cap NET_ADMIN, compose.yaml)`);
  }
  try {
    // 2. 캡처를 켠다. -U: 패킷마다 바로 쓰기, -Z root: 바인드 마운트에 쓰기
    await spawn(
      SUB,
      "tcpdump",
      "-i",
      "eth0",
      "-U",
      "-Z",
      "root",
      "-w",
      `${OUT}/${name}.pcap`,
      "udp or igmp",
    );
    await sleep(1);

    // 3. 구독자, 1초 뒤 발행자. 발행자는 reader 를 찾고, 쓰고, 모두 확인받을 때까지 기다린다.
    const sub = ["reliable", "sub", "--interface", ADDRESS[SUB], "--seconds", String(SUB_SECONDS)];
    await spawn(SUB, ...logged(sub, `${OUT}/${name}.sub.log`));
    await sleep(1);
    log("publisher start");
    const pub = [
      "reliable",
      "pub",
      "--interface",
      ADDRESS[PUB],
      "--count",
      "100",
      "--period-ms",
      "20",
    ];
    const { ok } = await exec(PUB, ...logged(pub, `${OUT}/${name}.pub.log`));
    if (!ok) console.error("warning: publisher exited with an error (see pub.log)");

    // 4. 구독자가 스스로 끝나기를 기다린 뒤 tcpdump 를 끝낸다.
    while (await isRunning(SUB, "reliable")) await sleep(1);
    log("subscriber exited");
    await sleep(2);
    await exec(SUB, "pkill", "-TERM", "-x", "tcpdump");
    await sleep(1);
  } finally {
    if (s.loss > 0) await exec(PUB, "tc", "qdisc", "del", "dev", "eth0", "root");
  }

  const still = await leftovers();
  if (still.length) console.error(`warning: still left after the scenario: ${still.join(" ")}`);

  for (const ext of exts) {
    const path = `${HOST_OUT}/${name}.${ext}`;
    const size = (await exists(path)) ? `${(await Deno.stat(path)).size} bytes` : "missing";
    console.log(`  captures/${DIR}/${`${name}.${ext}`.padEnd(22)} ${size}`);
  }
  log("done");
}

await main(Deno.args);
