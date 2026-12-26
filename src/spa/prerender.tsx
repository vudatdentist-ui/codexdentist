import { renderToString } from "react-dom/server";
import { LandingPage } from "@/spa/public/landing/LandingPage";
import DocsPage, { metadata as docs } from "@/spa/public/DocsPage";
import FeaturesPage, { metadata as features } from "@/spa/public/FeaturesPage";
import { PublicOdontogram } from "@/components/PublicOdontogram";

/** Public pages written out as HTML at build time, so they can be read and indexed without running scripts. */
export const pages = [
  {
    file: "home",
    title: "Codexdentist - Nền tảng vận hành phòng khám nha khoa",
    description:
      "Quản lý lịch hẹn, hồ sơ bệnh nhân, điều trị, thu chi, kho và nhân sự trong một workspace cho cả phòng khám. Dùng thử miễn phí 30 ngày.",
    html: () => renderToString(<LandingPage />),
  },
  { file: "docs", title: String(docs.title), description: String(docs.description), html: () => renderToString(<DocsPage />) },
  { file: "features", title: String(features.title), description: String(features.description), html: () => renderToString(<FeaturesPage />) },
  {
    file: "odontogram",
    title: "Odontogram 5 mặt | Codexdentist",
    description:
      "Mô hình odontogram FDI tương tác với năm mặt răng Mesial, Distal, Buccal, Lingual và Occlusal hoặc Incisal.",
    html: () => renderToString(<PublicOdontogram />),
  },
  {
    file: "signup",
    title: "Dùng thử miễn phí 30 ngày | Codexdentist",
    description: "Tạo tài khoản Codexdentist cho phòng khám và dùng thử miễn phí trong 30 ngày.",
    html: () => "",
  },
];
