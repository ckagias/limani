import cargo from '../../../Cargo.toml?raw';

export const version = cargo.match(/^version = "(.+)"/m)![1];
export const repo = 'https://github.com/ckagias/limani';
export const download = `${repo}/releases/latest`;

/** An internal address with the site's base in front: url('docs/dock/') */
export const url = (path = '') => `${import.meta.env.BASE_URL.replace(/\/$/, '')}/${path}`;
