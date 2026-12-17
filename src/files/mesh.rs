use super::*;
use crate::language::text as t;
pub(super) fn supported(mime: Option<&str>) -> bool {
    matches!(mime, Some("model/obj" | "model/stl"))
}
pub async fn model(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::identity(&db, &headers).await?;
    if !a.clinical() || !configured() || !valid_id(&id) {
        return Err(Failure::Forbidden);
    }
    let row=db.query_opt(r#"SELECT f.title,f."mimeType",p.id FROM "PatientFile" f JOIN "Patient" p ON p.id=f."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
WHERE f."organizationId"=$1 AND f."clinicId"=$2 AND f.id=$3 AND f."virusScanStatus"='CLEAN' AND f."storageProvider"='local' AND (f."retentionUntil" IS NULL OR f."retentionUntil">now())"#,&[&a.org,&a.clinic,&id]).await?.ok_or(Failure::Forbidden)?;
    if !supported(row.get(1)) {
        return Err(Failure::Forbidden);
    }
    Ok(crate::views::workspace(
        &a,
        "Mô hình 3D",
        html! {
        section.panel {
        a href=(format!("/journey?patient={}",row.get::<_,&str>(2))){(t("Quay lại hồ sơ"))}
        h2{(row.get::<_,&str>(0))}
        canvas id="model" aria-label=(t("Mô hình 3D")) {}
        p id="model-status" role="status" data-unavailable=(t("Trình duyệt chưa hỗ trợ WebGL 2. Hãy bật tăng tốc đồ họa.")) data-ready=(t("Kéo để xoay, cuộn để phóng to hoặc thu nhỏ.")) data-error=(t("Không thể xem mô hình. Kiểm tra quyền truy cập và định dạng tệp.")){(t("Đang tải mô hình…"))}
        div id="model-tools" {
        @for (op,label) in [("left","Xoay trái"),("right","Xoay phải"),("up","Xoay lên"),("down","Xoay xuống"),("in","Phóng to"),("out","Thu nhỏ"),("reset","Đặt lại")]{
        button type="button" data-op=(op){(t(label))}
        }}
        small{(t("Chỉ xem hình dạng, không dùng để đo kích thước."))}
        }
        script defer src=(crate::views::asset("/model.js")){}
        },
    ))
}

type Point = [f32; 3];
const LIMIT: usize = 2_000_000;
fn point<'a>(mut fields: impl Iterator<Item = &'a str>) -> Option<Point> {
    Some([
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
    ])
}
fn obj(bytes: &[u8]) -> Option<Vec<Point>> {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for line in std::str::from_utf8(bytes).ok()?.lines() {
        let mut fields = line.split('#').next()?.split_ascii_whitespace();
        match fields.next() {
            Some("v") => {
                if vertices.len() >= LIMIT {
                    return None;
                }
                let v = point(fields)?;
                if !v.into_iter().all(f32::is_finite) {
                    return None;
                }
                vertices.push(v)
            }
            Some("f") => {
                let mut face = fields.map(|token| {
                    let i = token.split('/').next()?.parse::<isize>().ok()?;
                    let index = if i < 0 {
                        vertices.len().checked_add_signed(i)?
                    } else {
                        usize::try_from(i).ok()?.checked_sub(1)?
                    };
                    vertices.get(index).copied()
                });
                let first = face.next()??;
                let mut previous = face.next()??;
                let mut count = 2;
                for next in face {
                    count += 1;
                    if count > 4 || triangles.len() >= 3 * LIMIT {
                        return None;
                    }
                    let end = next?;
                    triangles.extend([first, previous, end]);
                    previous = end;
                }
                if count < 3 {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some(triangles)
}

fn stl(bytes: &[u8]) -> Option<Vec<Point>> {
    if let Some(header) = bytes.get(80..84) {
        let n = u32::from_le_bytes(header.try_into().ok()?) as usize;
        if n <= LIMIT && bytes.len() == 84 + 50 * n {
            let mut vertices = Vec::with_capacity(3 * n);
            for face in bytes[84..].as_chunks::<50>().0 {
                for v in face[12..48].as_chunks::<12>().0 {
                    vertices.push(std::array::from_fn(|i| {
                        f32::from_le_bytes(
                            v[4 * i..4 * i + 4].try_into().expect("fixed coordinate"),
                        )
                    }));
                }
            }
            return Some(vertices);
        }
    }
    let mut lines = std::str::from_utf8(bytes)
        .ok()?
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if lines.next()?.split_ascii_whitespace().next()? != "solid" {
        return None;
    }
    let mut vertices = Vec::new();
    loop {
        let line = lines.next()?;
        if line.split_ascii_whitespace().next()? == "endsolid" {
            return lines.next().is_none().then_some(vertices);
        }
        if !line.starts_with("facet ")
            || vertices.len() >= 3 * LIMIT
            || !lines.next()?.split_ascii_whitespace().eq(["outer", "loop"])
        {
            return None;
        }
        for _ in 0..3 {
            let mut fields = lines.next()?.split_ascii_whitespace();
            if fields.next()? != "vertex" {
                return None;
            }
            vertices.push(point(fields)?);
        }
        if lines.next()? != "endloop" || lines.next()? != "endfacet" {
            return None;
        }
    }
}

pub(super) fn decode(data: &[u8], binary_or_ascii_stl: bool) -> Option<Vec<u8>> {
    let points = if binary_or_ascii_stl {
        stl(data)?
    } else {
        obj(data)?
    };
    let mut low = *points.first()?;
    let mut high = low;
    for p in &points {
        for i in 0..3 {
            if !p[i].is_finite() {
                return None;
            }
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
    }
    let span = (0..3).map(|i| high[i] - low[i]).fold(0f32, f32::max);
    if !span.is_finite() || span == 0.0 {
        return None;
    }
    let mut out = Vec::with_capacity(points.len() * 12);
    for p in points {
        for i in 0..3 {
            out.extend((((p[i] - low[i]) - (high[i] - low[i]) * 0.5) / span).to_le_bytes());
        }
    }
    Some(out)
}
#[test]
fn formats_and_bounds() {
    let expected = decode(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3/1 -2/2 -1/3", false).unwrap();
    assert_eq!(expected.len(), 36);
    let ascii=b"solid test\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid";
    assert_eq!(decode(ascii, true).unwrap(), expected);
    let mut binary = [0; 134];
    binary[80] = 1;
    for offset in [108, 124] {
        binary[offset..offset + 4].copy_from_slice(&1f32.to_le_bytes())
    }
    assert_eq!(decode(&binary, true).unwrap(), expected);
    assert!(decode(&binary[..133], true).is_none());
    binary[108..112].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(decode(&binary, true).is_none());
    for invalid in [
        "v 0 0 0\nf 1 1 1",
        "v NaN 1 2\nf 1 1 1",
        "v 0 1 2\nf 1 2 3",
        "v 0 1 2\nf 1 -2 1",
    ] {
        assert!(decode(invalid.as_bytes(), false).is_none())
    }
}
