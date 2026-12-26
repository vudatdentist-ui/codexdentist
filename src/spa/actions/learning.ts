import { runFormAction } from "../api";

/** What the person is told when an action is refused rather than broken. */
const refused = {
  400: "learning-missing",
  403: "learning-denied",
  413: "files-too-large",
  415: "files-unsupported",
};

export async function createLearningContentAction(formData: FormData) {
  await runFormAction("/actions/learning/createLearningContentAction", formData, {
    basePath: "/learning",
    successNotice: "learning-content-saved",
    errorNotice: "learning-database",
    statusNotices: refused,
  });
}

export async function assignLearningContentAction(formData: FormData) {
  await runFormAction("/actions/learning/assignLearningContentAction", formData, {
    basePath: "/learning",
    successNotice: "learning-assigned",
    errorNotice: "learning-database",
    statusNotices: refused,
  });
}

export async function updateLearningEnrollmentStatusAction(formData: FormData) {
  await runFormAction("/actions/learning/updateLearningEnrollmentStatusAction", formData, {
    basePath: "/learning",
    successNotice: "learning-progress-updated",
    errorNotice: "learning-database",
    statusNotices: { ...refused, 400: "learning-score-invalid" },
  });
}
