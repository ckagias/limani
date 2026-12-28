// The wallpapers of the Seasons section, made into pictures from their drawings in
// assets/seasons when the site is built: the drawings are too detailed to send as they are.
import type { APIRoute } from 'astro';
import sharp from 'sharp';

const drawings = import.meta.glob<string>('../../assets/seasons/*.svg', { eager: true, query: '?raw', import: 'default' });

export const getStaticPaths = () =>
  Object.entries(drawings).map(([file, drawing]) => ({ params: { season: file.match(/(\w+)\.svg$/)![1] }, props: { drawing } }));

export const GET: APIRoute = async ({ props }) => {
  const picture = await sharp(Buffer.from(props.drawing)).resize(1200).webp({ quality: 82 }).toBuffer();
  return new Response(new Uint8Array(picture), { headers: { 'Content-Type': 'image/webp' } });
};
