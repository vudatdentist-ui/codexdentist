import { forwardRef, type ImgHTMLAttributes } from "react";

type StaticImageData = {
  src: string;
  height?: number;
  width?: number;
};

export type ImageProps = Omit<ImgHTMLAttributes<HTMLImageElement>, "src"> & {
  src: string | StaticImageData;
  alt: string;
  fill?: boolean;
  priority?: boolean;
  quality?: number;
  placeholder?: string;
  blurDataURL?: string;
  unoptimized?: boolean;
  loader?: unknown;
};

const Image = forwardRef<HTMLImageElement, ImageProps>(function Image(
  {
    src,
    alt,
    fill,
    priority,
    quality: _quality,
    placeholder: _placeholder,
    blurDataURL: _blurDataURL,
    unoptimized: _unoptimized,
    loader: _loader,
    style,
    loading,
    ...rest
  },
  ref,
) {
  const resolvedSrc = typeof src === "string" ? src : src.src;
  const fillStyle = fill
    ? {
        position: "absolute" as const,
        inset: 0,
        width: "100%",
        height: "100%",
        ...style,
      }
    : style;

  return (
    <img
      ref={ref}
      src={resolvedSrc}
      alt={alt}
      loading={priority ? "eager" : loading}
      style={fillStyle}
      {...rest}
    />
  );
});

export default Image;
