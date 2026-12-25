import { Shop } from './shop';

interface Props { shop: Shop; onOpen?: (s: Shop) => void }

export const View: React.FC<Props> = ({ shop, onOpen }) => {
  const [open, setOpen] = useState<boolean>(false);
  return <Item.List shop={shop} onOpen={() => setOpen(!open)}>{shop.name}</Item.List>;
};

export default function Page<T,>(props: Props) { return <><View shop={props.shop} /></>; }
