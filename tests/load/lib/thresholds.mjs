// Missing observations or threshold results cannot establish a pass.
export function passes(duration, failures, limit) {
  return Number.isFinite(duration?.values?.['p(95)'])
    && Number.isFinite(failures?.values?.rate)
    && duration.thresholds?.[`p(95)<${limit}`]?.ok === true
    && failures.thresholds?.['rate<0.01']?.ok === true;
}
