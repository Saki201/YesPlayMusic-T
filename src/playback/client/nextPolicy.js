const CANDIDATE_LIMIT = 64;
const POLICY_TIMEOUT_MS = 120;

// 只暴露冻结的队列条目。校验返回值时复用这份候选引用，避免再次扫描主队列。
export async function proposeNext(job, resolve, entries, request) {
  // 默认后继排在首位，长队列尾部和倒序播放也能选到它。
  const candidates = job.entry ? [job.entry] : [];
  for (const entry of entries) {
    if (entry !== job.entry && entry.entryId !== request.currentEntryId)
      candidates.push(entry);
    if (candidates.length === CANDIDATE_LIMIT) break;
  }
  const deadlineMs = Date.now() + POLICY_TIMEOUT_MS;
  let timer;
  const fallback = new Promise(finish => {
    job.cancelPolicy = () => finish(null);
    timer = setTimeout(job.cancelPolicy, POLICY_TIMEOUT_MS);
  });
  const isCurrent = () =>
    !job.cancelled && job.cancelPolicy !== null && Date.now() <= deadlineMs;
  try {
    const result = await Promise.race([
      resolve(
        { ...request, candidates: Object.freeze(candidates), deadlineMs },
        isCurrent
      ),
      fallback,
    ]);
    if (!result || !isCurrent()) return null;
    return candidates.find(entry => entry.entryId === result.selectedEntryId);
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
    job.cancelPolicy = null;
  }
}
